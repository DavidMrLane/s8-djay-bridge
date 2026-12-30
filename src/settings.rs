//! Choices made on the controller that survive a restart.

use crate::skia_screen::WaveformStyle;
use std::path::{Path, PathBuf};

fn waveform_file() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Application Support/s8-djay-bridge/waveform-style"))
}

pub fn load_waveform_style() -> WaveformStyle {
    waveform_file().map_or_else(WaveformStyle::default, |path| read(&path))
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
