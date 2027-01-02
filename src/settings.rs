//! Choices made on the controller that survive a restart.

use crate::skia_screen::WaveformStyle;
use std::path::{Path, PathBuf};

fn waveform_file() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Application Support/s8-djay-bridge/waveform-style"))
}

/// Startup option: begin with the alternate waveform, whatever was used last.
const ALTERNATE_FLAG: &str = "--alternate-waveform";

/// Startup option: touching the Browse knob opens the library.
const BROWSE_TOUCH_FLAG: &str = "--browse-touch";

pub fn touch_opens_browser() -> bool {
    std::env::args_os().any(|arg| arg == BROWSE_TOUCH_FLAG)
}

pub fn load_waveform_style() -> WaveformStyle {
    startup_style(
        std::env::args_os().any(|arg| arg == ALTERNATE_FLAG),
        waveform_file().as_deref(),
    )
}

fn startup_style(alternate_flag: bool, remembered: Option<&Path>) -> WaveformStyle {
    if alternate_flag {
        return WaveformStyle::Alternate;
    }
    remembered.map_or_else(WaveformStyle::default, read)
}

pub fn save_waveform_style(style: WaveformStyle) {
    if let Some(path) = waveform_file()
        && let Err(error) = write(&path, style)
    {
        eprintln!("Could not remember the waveform style: {error}");
    }
}

/// A missing or unknown value falls back to the original waveform.
fn read(path: &Path) -> WaveformStyle {
    match std::fs::read_to_string(path).as_deref().map(str::trim) {
        Ok("alternate") => WaveformStyle::Alternate,
        _ => WaveformStyle::Original,
    }
}

fn write(path: &Path, style: WaveformStyle) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(
        path,
        match style {
            WaveformStyle::Original => "original\n",
            WaveformStyle::Alternate => "alternate\n",
        },
    )
}

#[test]
fn waveform_style_survives_a_restart() {
    let folder = std::env::temp_dir().join(format!("s8-settings-{}", std::process::id()));
    let path = folder.join("nested/waveform-style");
    assert_eq!(read(&path), WaveformStyle::Original);
    for style in [WaveformStyle::Alternate, WaveformStyle::Original] {
        write(&path, style).unwrap();
        assert_eq!(read(&path), style);
    }
    std::fs::write(&path, "nonsense").unwrap();
    assert_eq!(read(&path), WaveformStyle::Original);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn startup_flag_wins_over_the_remembered_waveform() {
    let folder = std::env::temp_dir().join(format!("s8-startup-{}", std::process::id()));
    let path = folder.join("waveform-style");
    assert_eq!(startup_style(false, None), WaveformStyle::Original);
    assert_eq!(startup_style(true, None), WaveformStyle::Alternate);
    write(&path, WaveformStyle::Original).unwrap();
    assert_eq!(startup_style(true, Some(&path)), WaveformStyle::Alternate);
    // The flag only applies to that run; it does not change the remembered choice.
    assert_eq!(startup_style(false, Some(&path)), WaveformStyle::Original);
    write(&path, WaveformStyle::Alternate).unwrap();
    assert_eq!(startup_style(false, Some(&path)), WaveformStyle::Alternate);
    std::fs::remove_dir_all(folder).unwrap();
}
