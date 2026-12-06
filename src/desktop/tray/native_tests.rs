use super::*;
use std::ptr::null_mut;

#[test]
#[ignore = "requires an interactive Windows shell and notification area"]
fn native_minimize_and_both_restore_routes() -> anyhow::Result<()> {
    struct Fixture(HWND);
    impl Drop for Fixture {
        fn drop(&mut self) {
            unsafe {
                DestroyWindow(self.0);
            }
        }
    }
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
    let fixture = Fixture(hwnd);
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
