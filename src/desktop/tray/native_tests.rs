use super::*;
use std::ptr::null_mut;

struct Fixture(HWND);
impl Drop for Fixture {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0);
        }
    }
}

fn fixture() -> Fixture {
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            w!("STATIC"),
            w!("Snepit tray smoke test"),
            WS_OVERLAPPEDWINDOW,
            50,
            50,
            240,
            160,
            null_mut(),
            null_mut(),
            GetModuleHandleW(std::ptr::null()),
            null_mut(),
        )
    };
    assert!(!hwnd.is_null());
    Fixture(hwnd)
}

#[test]
#[ignore = "activates two windows; run on a disposable Windows desktop"]
fn remembers_another_process_even_when_activate_has_no_previous_hwnd() -> anyhow::Result<()> {
    use std::{
        process::{Child, Command},
        time::{Duration, Instant},
    };
    struct OwnedChild(Child);
    impl Drop for OwnedChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let fixture = fixture();
    const CHILD: &str = "SNEPIT_TEST_DESTINATION_WINDOW";
    if std::env::var_os(CHILD).is_some() {
        unsafe {
            ShowWindow(fixture.0, SW_SHOW);
            SetForegroundWindow(fixture.0);
        }
        // The parent terminates this fixture once it has checked the destination.
        std::thread::sleep(Duration::from_secs(20));
        return Ok(());
    }
    let state = Window::install(fixture.0, egui::Context::default())?;
    let child = OwnedChild(Command::new(std::env::current_exe()?)
        .args(["--ignored", "--exact", "tray::native::tests::remembers_another_process_even_when_activate_has_no_previous_hwnd"])
        .env(CHILD, "1").spawn()?);
    let deadline = Instant::now() + Duration::from_secs(15);
    let target = loop {
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if let Some(target) = state.foreground.previous()
            && target.process_id() == child.0.id()
        {
            break target;
        }
        anyhow::ensure!(
            Instant::now() < deadline,
            "No foreground event from the other GUI process"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    // No tray restore and no outgoing HWND supplied by the activation message.
    unsafe {
        ShowWindow(fixture.0, SW_SHOW);
        SetForegroundWindow(fixture.0);
        SendMessageW(fixture.0, WM_ACTIVATE, WA_ACTIVE as usize, 0);
    }
    assert!(state.foreground.previous() == Some(target));
    assert!(crate::tray::typing::Job::prepare(target, "a")?.is_for(Some(target)));
    Ok(())
}

#[test]
#[ignore = "requires an interactive Windows shell and notification area"]
fn native_minimize_and_both_restore_routes() -> anyhow::Result<()> {
    let fixture = fixture();
    let hwnd = fixture.0;
    let state = Window::install(hwnd, egui::Context::default())?;
    assert!(state.has_icon());
    state.bind(Shortcut::parse("Ctrl+Alt+J")?, || Ok(()))?;
    let id = state.binding.get().unwrap();
    assert!(
        state
            .bind(Shortcut::parse("Ctrl+Shift+J")?, || anyhow::bail!(
                "disk unavailable"
            ))
            .is_err()
    );
    assert_eq!(state.binding.get(), Some(id));
    for (msg, wp, lp) in [
        (WM_HOTKEY, id as usize, 0),
        (CALLBACK, 1, WM_LBUTTONUP as isize),
    ] {
        unsafe {
            ShowWindow(hwnd, SW_SHOW);
            ShowWindow(hwnd, SW_MINIMIZE);
            assert_eq!(IsWindowVisible(hwnd), 0);
            SendMessageW(hwnd, msg, wp, lp);
            assert_ne!(IsWindowVisible(hwnd), 0);
            assert_eq!(IsIconic(hwnd), 0);
        }
        assert!(state.search.take());
    }
    state.recording.set(true);
    unsafe {
        SendMessageW(hwnd, WM_KEYDOWN, 0x78, 0);
    } // F9
    assert_eq!(state.captured.take().map(|(_, vk)| vk), Some(0x78));
    unsafe {
        SendMessageW(hwnd, WM_KEYDOWN, 0x78, 1 << 30);
    }
    assert_eq!(state.captured.take(), None, "ignore auto-repeat");
    state.recording.set(false);
    unsafe {
        SendMessageW(hwnd, WM_KEYDOWN, 0x77, 0);
    }
    assert_eq!(state.captured.take(), None, "only listen in the dialog");
    state.bind(Shortcut::Off, || Ok(()))?;
    unsafe {
        SendMessageW(hwnd, WM_HOTKEY, id as usize, 0);
    }
    assert!(!state.search.take());
    drop(fixture);
    assert_eq!(Rc::strong_count(&state), 1);
    Ok(())
}
