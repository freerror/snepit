use super::*;

#[test]
fn shortcut_setting_round_trips_and_rejects_invalid_input() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("settings/desktop-shortcut.txt");
    assert_eq!(load(&path)?, Shortcut::DEFAULT);
    for text in [
        "Ctrl+Shift+Q",
        "Disabled",
        "Ctrl+Alt+Z",
        "Alt+2",
        "Ctrl+Alt+Shift+F8",
        "Ctrl+Space",
        "Win+Ctrl+Shift+G",
        "Win+Space",
        "F12",
        "F24",
    ] {
        let choice = Shortcut::parse(text)?;
        assert_eq!(choice.to_string(), text);
        save(&path, choice)?;
        assert!(load(&path)? == choice);
    }
    // Settings must round-trip even when the Windows label contains '+' or
    // the layout changes between recording and the next launch.
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    for vk in [VK_OEM_PLUS, VK_OEM_2, VK_OEM_102, VK_ADD, VK_DECIMAL] {
        let choice = Shortcut::chord(MOD_WIN | MOD_SHIFT, u32::from(vk))?;
        assert!(choice.to_string().starts_with("Win+Shift+"));
        save(&path, choice)?;
        assert_eq!(
            fs::read_to_string(&path)?.trim(),
            format!("Win+Shift+VK-{vk:02X}")
        );
        assert_eq!(load(&path)?, choice);
    }
    for vk in VK_F1..=VK_F24 {
        let choice = Shortcut::chord(0, u32::from(vk))?;
        assert_eq!(Shortcut::parse(&choice.setting())?, choice);
    }
    fs::write(&path, "Ctrl+Shift+Enter")?;
    assert!(load(&path).is_err());
    for invalid in ["A", "Shift+7", "Win", "F25", "Win+VK-FF", "Ctrl+Ctrl+S"] {
        assert!(Shortcut::parse(invalid).is_err(), "{invalid}");
    }
    Ok(())
}
