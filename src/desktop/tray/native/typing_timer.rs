use super::*;
use crate::tray::typing::{Job, keys_down};
use anyhow::{Context, Result, ensure};
use std::time::{Duration, Instant};

pub(super) const TIMER: usize = 0x534E5401;
#[derive(Default)]
pub(super) struct Typist {
    running: Cell<Option<Delivery>>,
    active: Cell<bool>,
    pub notice: Cell<Option<String>>,
}

struct Delivery {
    job: Job,
    wait: Option<Instant>,
}

impl Window {
    pub fn is_typing(&self) -> bool {
        self.typist.active.get()
    }

    pub fn prepare(&self, text: &str) -> Result<Job> {
        ensure!(
            self.has_icon() || self.binding.get().is_some(),
            "No tray icon or shortcut available to restore Snepit."
        );
        Job::prepare(
            self.foreground
                .previous()
                .context("No previous window. Focus the destination, then return to Snepit.")?,
            text,
        )
    }

    pub fn start(&self, job: Job) -> Result<()> {
        ensure!(
            job.is_for(self.foreground.previous()),
            "The previous window changed. Select the snippet again."
        );
        ensure!(
            unsafe { SetTimer(self.hwnd, TIMER, 15, None) } != 0,
            "Could not start typing timer."
        );
        self.typist.active.set(true);
        self.typist.running.set(Some(Delivery {
            job,
            wait: Some(Instant::now()),
        }));
        Ok(())
    }

    pub(super) fn stop_typing(&self, message: String) {
        if self.typist.active.replace(false) {
            unsafe {
                KillTimer(self.hwnd, TIMER);
            }
            self.typist.running.take();
            self.typist.notice.set(Some(message));
            self.ctx.request_repaint();
        }
    }

    pub(super) fn tick(&self) {
        let Some(mut delivery) = self.typist.running.take() else {
            return;
        };
        // Don't hold a borrow across ShowWindow/SetForegroundWindow, which can
        // synchronously dispatch activation or destruction messages.
        let result = if let Some(start) = delivery.wait {
            if keys_down() {
                if start.elapsed() < Duration::from_secs(3) {
                    Ok(false)
                } else {
                    Err(anyhow::anyhow!(
                        "Typing cancelled: release Enter and modifier keys."
                    ))
                }
            } else {
                delivery.wait = None;
                delivery.job.activate(self.hwnd).map(|()| false)
            }
        } else {
            delivery.job.step()
        };
        match result {
            Ok(true) => self.stop_typing("Finished typing snippet.".into()),
            Err(e) => self.stop_typing(e.to_string()),
            Ok(false) if self.typist.active.get() => self.typist.running.set(Some(delivery)),
            Ok(false) => (),
        }
    }
}
