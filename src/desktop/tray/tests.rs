use super::*;

#[test]
fn shortcut_setting_round_trips_and_rejects_invalid_input() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("settings/desktop-shortcut.txt");
    assert!(load(&path)? == Shortcut::CtrlAlt('S'));
    for choice in [
        Shortcut::CtrlShift('Q'),
        Shortcut::Off,
        Shortcut::CtrlAlt('Z'),
    ] {
        save(&path, choice)?;
        assert!(load(&path)? == choice);
    }
    fs::write(&path, "Ctrl+Shift+Enter")?;
    assert!(load(&path).is_err());
    Ok(())
}
