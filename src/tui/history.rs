use super::{App, modal::Modal};
use anyhow::Result;
use snepit::PreparedHistory;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};

#[derive(Default)]
pub(super) struct HistoryLoad {
    worker: Option<JoinHandle<Result<PreparedHistory>>>,
    failed: bool,
    cancelled: Arc<AtomicBool>,
}

impl Drop for HistoryLoad {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl App {
    pub fn start_history(&mut self) {
        if self.history_load.worker.is_some()
            || self.history_load.failed
            || (self.snippet_id().is_none()
                && !matches!(self.modal, Some(Modal::LoadingDeletedSnippets)))
        {
            return;
        }
        if let Some(job) = self.vault.history_job() {
            let cancelled = Arc::clone(&self.history_load.cancelled);
            match thread::Builder::new()
                .name("snepit-history".into())
                .spawn(move || job.run(|| cancelled.load(Ordering::Relaxed)))
            {
                Ok(worker) => self.history_load.worker = Some(worker),
                Err(error) => self.history_failed(error),
            }
        }
    }

    pub fn request_history(&mut self) {
        self.history_load.failed = false;
        self.start_history();
        self.sync_history();
    }

    pub fn history_loading(&self) -> bool {
        self.history_load.worker.is_some()
    }

    pub fn poll_history(&mut self) -> bool {
        if self
            .history_load
            .worker
            .as_ref()
            .is_some_and(|worker| worker.is_finished())
        {
            self.finish_history();
            return true;
        }
        false
    }

    pub(super) fn finish_history(&mut self) {
        let Some(worker) = self.history_load.worker.take() else {
            return;
        };
        // A release on the loading placeholder must never act on the revisions
        // that replace it. Modal content and other panes haven't changed.
        if self.modal.is_none() && !self.history_is_current() {
            self.pointer.cancel_in(self.lists[2]);
        }
        match worker.join() {
            Ok(Ok(history)) => {
                self.vault.accept_history(history);
                self.sync_history();
                if matches!(self.modal, Some(Modal::LoadingDeletedSnippets)) {
                    self.deleted_snippet_picker();
                }
            }
            Ok(Err(error)) => self.history_failed(format_args!("{error:#}")),
            Err(_) => self.history_failed("worker stopped unexpectedly"),
        }
    }

    pub(super) fn history_failed(&mut self, error: impl std::fmt::Display) {
        if matches!(self.modal, Some(Modal::LoadingDeletedSnippets)) {
            self.modal = None;
        }
        self.history_load.failed = true;
        self.notice = format!("History unavailable: {error}");
    }

    pub fn history_placeholder(&self) -> &'static str {
        if self.snippet_id().is_none() || self.history_is_current() {
            "No matching revisions"
        } else if self.history_loading() {
            "Loading history…"
        } else if self.history_load.failed {
            "History unavailable. H retries."
        } else {
            "H loads history"
        }
    }
}
