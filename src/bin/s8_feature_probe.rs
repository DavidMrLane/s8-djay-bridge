//! Probe for S8 mixer LEDs driven by the 0xF4 feature report.
//!
//! Known commands: 0x24 channel mode, 0x25 filter on, 0x26 headphone cue,
//! 0x28 startup capture. This tool lights each mask bit of the unknown
//! commands one at a time so a missing mixer LED can be located.
//!
//! Usage: cargo run --release --bin s8_feature_probe [-- --commands 27,29]

use anyhow::{Context, Result};
use encdr::{ControllerFilter, Encdr, EncdrConfig, LedValue};
use std::{thread, time::Duration};

const KNOWN: [u8; 4] = [0x24, 0x25, 0x26, 0x28];

fn main() -> Result<()> {
    let args = std::env::args().collect::<Vec<_>>();
    let commands: Vec<u8> = match args.windows(2).find(|pair| pair[0] == "--commands") {
        Some(pair) => pair[1]
            .split(',')
            .map(|c| u8::from_str_radix(c.trim().trim_start_matches("0x"), 16))
            .collect::<Result<_, _>>()
            .context("parsing --commands (hex, e.g. 27,29)")?,
        None => (0x20..=0x2f).filter(|c| !KNOWN.contains(c)).collect(),
    };

    let source = format!(
        "{}/descriptors/ni_kontrol_s8.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut descriptor: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&source).context("reading descriptor")?)?;
    let items = descriptor
        .pointer_mut("/quirks/feature_report_leds/items")
        .and_then(|v| v.as_object_mut())
        .context("descriptor has no feature_report_leds items")?;
    let mut steps = Vec::new();
    for &command in &commands {
        for (bit, label) in [
            (0x01u8, "bit 1"),
            (0x02, "bit 2"),
            (0x04, "bit 3"),
            (0x08, "bit 4"),
        ] {
            let name = format!("probe_{command:02x}_{bit:02x}");
            items.insert(
                name.clone(),
                serde_json::json!({ "command": format!("0x{command:02x}"), "mask": format!("0x{bit:02x}") }),
            );
            steps.push((name, command, label));
        }
    }
    let dir = std::env::temp_dir().join("s8_feature_probe_descriptors");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(
        dir.join("ni_kontrol_s8.json"),
        serde_json::to_string_pretty(&descriptor)?,
    )?;

    let mut encdr = Encdr::new(EncdrConfig {
        descriptor_dirs: vec![dir.to_string_lossy().into_owned()],
        skip_builtins: true,
        supported_controllers: Some(ControllerFilter::from("NI Kontrol S8")),
        ..EncdrConfig::default()
    })
    .context("initializing Encdr")?;

    eprintln!("Esperando el Kontrol S8...");
    let device = encdr
        .wait_for_controller_timeout(
            ControllerFilter::from("NI Kontrol S8"),
            Duration::from_secs(10),
        )
        .context("waiting for the NI Kontrol S8")?;
    for _ in 0..40 {
        if encdr.has_control(device) {
            break;
        }
        thread::sleep(Duration::from_millis(250));
    }
    anyhow::ensure!(
        encdr.has_control(device),
        "el S8 está en uso (¿bridge abierto?)"
    );
    thread::sleep(Duration::from_millis(800));

    eprintln!("Mira los botones del mixer. Cada prueba dura 1.5 s.\n");
    for (name, command, label) in &steps {
        eprintln!("Prueba {command:02X} {label}");
        encdr.set_led(device, name, LedValue::Bright);
        thread::sleep(Duration::from_millis(1500));
        encdr.set_led(device, name, LedValue::Off);
        thread::sleep(Duration::from_millis(400));
    }
    eprintln!("\nListo.");
    encdr.shutdown();
    Ok(())
}
