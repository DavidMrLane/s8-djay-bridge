use anyhow::{Context, Result};
use encdr::{ControllerFilter, Encdr, EncdrConfig};
use std::{process::Command, thread, time::Duration};

fn main() -> Result<()> {
    let args = std::env::args().collect::<Vec<_>>();
    let replay_capture = args
        .windows(2)
        .find(|pair| pair[0] == "--replay-capture")
        .map(|pair| pair[1].clone());
    let replay_frame = args
        .windows(2)
        .find(|pair| pair[0] == "--frame")
        .map(|pair| pair[1].parse::<u32>())
        .transpose()
        .context("parsing --frame")?
        .unwrap_or(868);
    let clear_full_after_replay = args.iter().any(|arg| arg == "--clear-full-after");
    let keep_mixer_mode_after_replay = args.iter().any(|arg| arg == "--keep-mixer-mode");
    let clear_fx_sq_only = args.iter().any(|arg| arg == "--clear-fx-sq-only");
    let snap_only = std::env::args().any(|arg| arg == "--snap-only");
    let scan_unknown = std::env::args().any(|arg| arg == "--scan-unknown");
    let scan_doc_candidates = std::env::args().any(|arg| arg == "--scan-doc-candidates");
    let left_candidate = std::env::args().any(|arg| arg == "--left-candidate");
    let absolute_candidates = std::env::args().any(|arg| arg == "--absolute-candidates");
    let handshake_only = std::env::args().any(|arg| arg == "--handshake-only");
    let scan_mixer_controls = std::env::args().any(|arg| arg == "--scan-mixer-controls");
    let confirm_controls = std::env::args().any(|arg| arg == "--confirm-controls");
    let scan_deck_fx_loop = std::env::args().any(|arg| arg == "--scan-deck-fx-loop");
    let scan_mixer_vu_individual = std::env::args().any(|arg| arg == "--scan-mixer-vu-individual");
    let scan_mixer_vu_duplicate_prefix =
        std::env::args().any(|arg| arg == "--scan-mixer-vu-duplicate-prefix");
    let scan_mixer_vu_short = std::env::args().any(|arg| arg == "--scan-mixer-vu-short");
    let scan_deck_strip_vu_candidate =
        std::env::args().any(|arg| arg == "--scan-deck-strip-vu-candidate");
    let scan_master_vu_absolute = std::env::args().any(|arg| arg == "--scan-master-vu-absolute");
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let mut encdr = Encdr::new(EncdrConfig {
        descriptor_dirs: vec![format!("{}/probe_descriptors", env!("CARGO_MANIFEST_DIR"))],
        skip_builtins: true,
        supported_controllers: Some(ControllerFilter::from("NI Kontrol S8")),
        ..EncdrConfig::default()
    })
    .context("initializing Encdr")?;

    eprintln!("Waiting for the NI Kontrol S8...");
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
    if !encdr.has_control(device) {
        anyhow::bail!("Encdr connected but does not own S8 control output");
    }

    eprintln!("Control output ready; sending the mixer setup command.");
    encdr.set_led_in_group(
        device,
        "mixer_mode",
        "mixer_mode_enable",
        encdr::LedValue::Single(1),
    );
    thread::sleep(Duration::from_millis(500));

    if let Some(capture) = replay_capture {
        let filter = format!(
            "frame.number == {replay_frame} && usb.darwin.endpoint_address == 0x03 && usb.capdata"
        );
        let output = Command::new("tshark")
            .args([
                "-r",
                &capture,
                "-Y",
                &filter,
                "-T",
                "fields",
                "-e",
                "usb.capdata",
            ])
            .output()
            .context("running tshark to extract the captured HID report")?;
        if !output.status.success() {
            anyhow::bail!("tshark failed: {}", String::from_utf8_lossy(&output.stderr));
        }
        let hex = String::from_utf8(output.stdout).context("decoding tshark output")?;
        let hex = hex.trim();
        anyhow::ensure!(
            !hex.is_empty(),
            "no USB OUT data found at capture frame {replay_frame}"
        );
        let bytes = hex
            .as_bytes()
            .chunks_exact(2)
            .map(|pair| {
                u8::from_str_radix(std::str::from_utf8(pair).unwrap_or(""), 16)
                    .context("parsing captured report hex")
            })
            .collect::<Result<Vec<_>>>()?;
        anyhow::ensure!(
            bytes.len() == 74 && bytes.first() == Some(&0x82),
            "expected a 74-byte 0x82 report, got {} bytes with report ID {:?}",
            bytes.len(),
            bytes.first()
        );

        eprintln!(
            "Replaying captured 74-byte 0x82 report from frame {replay_frame} for 3 seconds."
        );
        let mut payload = bytes[1..].to_vec();
        eprintln!(
            "Encdr control ownership before replay: {}",
            encdr.has_control(device)
        );
        if clear_fx_sq_only {
            // Captured payload offsets 44–51 are confirmed mixer FX / Snap / Quantize LEDs;
            // 52–53 are the Channel D FX buttons. Preserve every other captured byte.
            payload[44..54].fill(0);
            encdr.set_led_strip_in_group(
                device,
                "mixer_capture_replay",
                "captured_full_report",
                &payload,
            );
            eprintln!(
                "Cleared captured mixer payload offsets 44–53; holding mode without shutdown cleanup."
            );
            thread::sleep(Duration::from_secs(1));
            std::mem::forget(encdr);
            std::process::exit(0);
        }
        encdr.set_led_strip_in_group(
            device,
            "mixer_capture_replay",
            "captured_full_report",
            &payload,
        );
        thread::sleep(Duration::from_secs(3));
        eprintln!(
            "Encdr control ownership before B-meter clear: {}",
            encdr.has_control(device)
        );

        // Keep mixer mode enabled but clear all candidate channel-meter bytes and FX/S/Q LEDs.
        payload[0..44].fill(0);
        payload[44..54].fill(0);
        encdr.set_led_strip_in_group(
            device,
            "mixer_capture_replay",
            "captured_full_report",
            &payload,
        );
        thread::sleep(Duration::from_millis(500));
        eprintln!("Replay complete; candidate channel-meter and FX/S/Q bytes cleared.");
        if clear_full_after_replay {
            eprintln!("Sending a full-length all-zero mixer report to clear residual LEDs.");
            eprintln!(
                "Encdr control ownership before full clear: {}",
                encdr.has_control(device)
            );
            encdr.set_led_strip_in_group(
                device,
                "mixer_capture_replay",
                "captured_full_report",
                &[0; 73],
            );
            thread::sleep(Duration::from_secs(1));
            eprintln!(
                "All-zero mixer report queued; control ownership now: {}",
                encdr.has_control(device)
            );
            eprintln!("Holding before Encdr shutdown for 5 seconds; watch Channel C's bottom LED.");
            thread::sleep(Duration::from_secs(5));
        }
        if keep_mixer_mode_after_replay {
            eprintln!("Leaving mixer mode enabled; skipping Encdr shutdown cleanup.");
            std::mem::forget(encdr);
            std::process::exit(0);
        }
        return Ok(());
    }

    if scan_mixer_vu_duplicate_prefix {
        eprintln!(
            "Scanning 0x82 VU offsets 0–43 individually with the legacy two-byte 0x82 0x82 header (310-byte report). "
        );
        let mut values = [0u8; 44];
        for offset in 0..44 {
            values.fill(0);
            values[offset] = 0x7f;
            let channel = match offset / 11 {
                0 => 3,
                1 => 1,
                2 => 2,
                _ => 4,
            };
            let segment = offset % 11 + 1;
            eprintln!("Duplicate-prefix VU channel {channel}, segment {segment} (0x82:{offset})");
            encdr.set_led_strip_in_group(
                device,
                "mixer_duplicate_header",
                "mixer_vu_dup_header_probe",
                &values,
            );
            thread::sleep(Duration::from_millis(800));
            values.fill(0);
            encdr.set_led_strip_in_group(
                device,
                "mixer_duplicate_header",
                "mixer_vu_dup_header_probe",
                &values,
            );
            thread::sleep(Duration::from_millis(200));
        }
        eprintln!("Duplicate-prefix VU scan complete; probe LEDs cleared.");
        return Ok(());
    }

    if scan_master_vu_absolute {
        eprintln!(
            "Scanning candidate master VU absolute indices 154–171 one at a time using 309-byte 0x81 reports."
        );
        for (group, name, start) in [
            ("right_vu_master_probe", "MASTER LEFT", 154usize),
            ("right_vu_master_probe", "MASTER RIGHT", 163usize),
        ] {
            let mut values = [0u8; 9];
            for segment in 0..9 {
                values.fill(0);
                values[segment] = 0x7f;
                eprintln!("{name} segment {} (0x81:{})", segment + 1, start + segment);
                let item = if start == 154 {
                    "master_vu_left_absolute_candidate"
                } else {
                    "master_vu_right_absolute_candidate"
                };
                encdr.set_led_strip_in_group(device, group, item, &values);
                thread::sleep(Duration::from_millis(800));
                values.fill(0);
                encdr.set_led_strip_in_group(device, group, item, &values);
                thread::sleep(Duration::from_millis(200));
            }
        }
        eprintln!("Master VU candidate scan complete; probe LEDs cleared.");
        return Ok(());
    }

    if scan_deck_strip_vu_candidate {
        eprintln!(
            "Testing source-derived 15-LED VU start 0x5e (offsets 94–108) using the 119-byte deck report, one LED at a time."
        );
        for (group, label) in [("left_deck_probe", "LEFT"), ("right_deck_probe", "RIGHT")] {
            let mut values = [0u8; 15];
            for offset in 94..=108 {
                values.fill(0);
                values[offset - 94] = 0x7f;
                eprintln!("{label} prefix offset {offset}; watch channel meter and touchstrip");
                encdr.set_led_strip_in_group(device, group, "deck_vu_candidate", &values);
                thread::sleep(Duration::from_millis(800));
                values.fill(0);
                encdr.set_led_strip_in_group(device, group, "deck_vu_candidate", &values);
                thread::sleep(Duration::from_millis(200));
            }
        }
        eprintln!("Deck-report VU candidate scan complete; probe LEDs cleared.");
        return Ok(());
    }

    if scan_mixer_vu_short {
        eprintln!(
            "Scanning mixer VU offsets 0–43 individually with the short 74-byte 0x82 report."
        );
        let mut values = [0u8; 44];
        for offset in 0..44 {
            values.fill(0);
            values[offset] = 0x7f;
            let channel = match offset / 11 {
                0 => 3,
                1 => 1,
                2 => 2,
                _ => 4,
            };
            let segment = offset % 11 + 1;
            eprintln!("Short report: channel {channel}, segment {segment} (0x82:{offset})");
            encdr.set_led_strip_in_group(device, "mixer_short", "mixer_vu_short_probe", &values);
            thread::sleep(Duration::from_millis(800));
            values.fill(0);
            encdr.set_led_strip_in_group(device, "mixer_short", "mixer_vu_short_probe", &values);
            thread::sleep(Duration::from_millis(200));
        }
        eprintln!("Short mixer VU scan complete; probe LEDs cleared.");
        return Ok(());
    }

    if scan_mixer_vu_individual {
        eprintln!(
            "Scanning mixer VU offsets 0–43 one at a time; 0x82 groups map to channels 3, 1, 2, 4 in order."
        );
        let mut values = [0u8; 44];
        for offset in 0..44 {
            values.fill(0);
            values[offset] = 0x7f;
            let channel = match offset / 11 {
                0 => 3,
                1 => 1,
                2 => 2,
                _ => 4,
            };
            let segment = offset % 11 + 1;
            eprintln!("Mixer VU channel {channel}, segment {segment} (0x82:{offset})");
            encdr.set_led_strip_in_group(device, "mixer", "mixer_vu_probe", &values);
            thread::sleep(Duration::from_millis(800));
            values.fill(0);
            encdr.set_led_strip_in_group(device, "mixer", "mixer_vu_probe", &values);
            thread::sleep(Duration::from_millis(200));
        }
        eprintln!("Individual mixer VU scan complete; probe LEDs cleared.");
        return Ok(());
    }

    if scan_deck_fx_loop {
        eprintln!(
            "Scanning left/right deck FX LEDs (24–28), then loop encoder LEDs (60–67), one offset at a time."
        );
        for (group, label, start, count) in [
            ("left_deck_probe", "LEFT FX", 24usize, 5usize),
            ("right_deck_probe", "RIGHT FX", 24usize, 5usize),
            ("left_deck_probe", "LEFT loop encoder", 60usize, 8usize),
            ("right_deck_probe", "RIGHT loop encoder", 60usize, 8usize),
        ] {
            for i in 0..count {
                let offset = start + i;
                let (strip, strip_index) = if start == 24 {
                    ("deck_fx_probe", i)
                } else {
                    ("loop_encoder_probe", i)
                };
                let mut values = vec![0u8; count];
                values[strip_index] = 0x7f;
                eprintln!("{label}, prefix group {group}, offset {offset}");
                encdr.set_led_strip_in_group(device, group, strip, &values);
                thread::sleep(Duration::from_millis(1100));
                values.fill(0);
                encdr.set_led_strip_in_group(device, group, strip, &values);
                thread::sleep(Duration::from_millis(250));
            }
        }
        eprintln!("FX and loop encoder scan complete; probe LEDs cleared.");
        return Ok(());
    }

    if confirm_controls {
        eprintln!("Confirming mixer offsets 44–51; each is held for 2 seconds.");
        let mut values = [0u8; 10];
        for offset in 44..=51 {
            values.fill(0);
            values[offset - 44] = 0x7f;
            eprintln!("Mixer offset {offset}");
            encdr.set_led_strip_in_group(device, "mixer", "mixer_control_probe", &values);
            thread::sleep(Duration::from_secs(2));
            values.fill(0);
            encdr.set_led_strip_in_group(device, "mixer", "mixer_control_probe", &values);
            thread::sleep(Duration::from_millis(500));
        }
        eprintln!("Confirmation scan complete; probe LEDs cleared.");
        return Ok(());
    }

    if scan_mixer_controls {
        eprintln!("Pulsing mixer offsets 44–53 individually; each is held for 1.5 seconds.");
        let mut values = [0u8; 10];
        for offset in 44..=53 {
            values.fill(0);
            values[offset - 44] = 0x7f;
            eprintln!("Mixer offset {offset}");
            encdr.set_led_strip_in_group(device, "mixer", "mixer_control_probe", &values);
            thread::sleep(Duration::from_millis(1500));
            values.fill(0);
            encdr.set_led_strip_in_group(device, "mixer", "mixer_control_probe", &values);
            thread::sleep(Duration::from_millis(300));
        }
        eprintln!("Mixer-control scan complete; probe LEDs cleared.");
        return Ok(());
    }

    if handshake_only {
        eprintln!(
            "Handshake-only test: [0xf3, 0x01] was sent; no LED data report will follow. Observe for 3 seconds."
        );
        thread::sleep(Duration::from_secs(3));
        eprintln!("Handshake-only test complete.");
        return Ok(());
    }

    if absolute_candidates {
        eprintln!(
            "Testing source indices as raw payload offsets; each meter candidate is held for 2 seconds."
        );
        let meter = [0x7f; 15];
        eprintln!("Channel A VU source indices 247–261 under prefix 0x82");
        encdr.set_led_strip_in_group(device, "mixer", "mixer_vu_absolute_candidate", &meter);
        thread::sleep(Duration::from_secs(2));
        encdr.set_led_strip_in_group(device, "mixer", "mixer_vu_absolute_candidate", &[0; 15]);
        thread::sleep(Duration::from_millis(500));

        let master = [0x7f; 9];
        eprintln!("Master left VU source indices 154–162 under prefix 0x81");
        encdr.set_led_strip_in_group(
            device,
            "right_vu_master_probe",
            "master_vu_left_absolute_candidate",
            &master,
        );
        thread::sleep(Duration::from_secs(2));
        encdr.set_led_strip_in_group(
            device,
            "right_vu_master_probe",
            "master_vu_left_absolute_candidate",
            &[0; 9],
        );
        thread::sleep(Duration::from_millis(500));

        eprintln!("Master right VU source indices 163–171 under prefix 0x81");
        encdr.set_led_strip_in_group(
            device,
            "right_vu_master_probe",
            "master_vu_right_absolute_candidate",
            &master,
        );
        thread::sleep(Duration::from_secs(2));
        encdr.set_led_strip_in_group(
            device,
            "right_vu_master_probe",
            "master_vu_right_absolute_candidate",
            &[0; 9],
        );
        thread::sleep(Duration::from_millis(500));
        eprintln!("Absolute-candidate test complete; probe LEDs cleared.");
        return Ok(());
    }

    if left_candidate {
        eprintln!("Holding the documented channel-A VU candidate 0x80:94–108 for 3 seconds.");
        let values = [0x7f; 15];
        encdr.set_led_strip_in_group(
            device,
            "left_vu_mode_probe",
            "channel_a_vu_candidate",
            &values,
        );
        thread::sleep(Duration::from_secs(3));
        encdr.set_led_strip_in_group(
            device,
            "left_vu_mode_probe",
            "channel_a_vu_candidate",
            &[0; 15],
        );
        thread::sleep(Duration::from_millis(500));
        eprintln!("Candidate cleared.");
        return Ok(());
    }

    if scan_doc_candidates {
        eprintln!("Testing documented alternatives; each candidate is held for 2 seconds.");
        eprintln!("Snap candidate 0x81:94");
        encdr.set_led_in_group(
            device,
            "right_vu_master_probe",
            "snap_address_candidate",
            encdr::LedValue::Bright,
        );
        thread::sleep(Duration::from_secs(2));
        encdr.set_led_in_group(
            device,
            "right_vu_master_probe",
            "snap_address_candidate",
            encdr::LedValue::Off,
        );
        thread::sleep(Duration::from_millis(500));

        let channel_a = [0x7f; 15];
        eprintln!("Channel A VU candidate 0x80:94–108");
        encdr.set_led_strip_in_group(
            device,
            "left_vu_mode_probe",
            "channel_a_vu_candidate",
            &channel_a,
        );
        thread::sleep(Duration::from_secs(2));
        encdr.set_led_strip_in_group(
            device,
            "left_vu_mode_probe",
            "channel_a_vu_candidate",
            &[0; 15],
        );
        thread::sleep(Duration::from_millis(500));

        let master = [0x7f; 9];
        eprintln!("Master left VU candidate 0x81:36–44");
        encdr.set_led_strip_in_group(
            device,
            "right_vu_master_probe",
            "master_vu_left_candidate",
            &master,
        );
        thread::sleep(Duration::from_secs(2));
        encdr.set_led_strip_in_group(
            device,
            "right_vu_master_probe",
            "master_vu_left_candidate",
            &[0; 9],
        );
        thread::sleep(Duration::from_millis(500));

        eprintln!("Master right VU candidate 0x81:45–53");
        encdr.set_led_strip_in_group(
            device,
            "right_vu_master_probe",
            "master_vu_right_candidate",
            &master,
        );
        thread::sleep(Duration::from_secs(2));
        encdr.set_led_strip_in_group(
            device,
            "right_vu_master_probe",
            "master_vu_right_candidate",
            &[0; 9],
        );
        thread::sleep(Duration::from_millis(500));
        eprintln!("Documented-candidate test complete; probe LEDs cleared.");
        return Ok(());
    }

    if scan_unknown {
        eprintln!("Scanning mixer offsets 54–72 one at a time; each is on for 800 ms.");
        let mut candidate = [0u8; 19];
        for offset in 54..=72 {
            candidate.fill(0);
            candidate[offset - 54] = 0x7f;
            eprintln!("Mixer offset {offset}");
            encdr.set_led_strip_in_group(device, "mixer", "mixer_unknown_probe", &candidate);
            thread::sleep(Duration::from_millis(800));
            candidate.fill(0);
            encdr.set_led_strip_in_group(device, "mixer", "mixer_unknown_probe", &candidate);
            thread::sleep(Duration::from_millis(400));
        }
        eprintln!("Unknown-offset scan complete; probe LEDs cleared.");
        return Ok(());
    }

    eprintln!("Positive control: blinking Snap LED at mixer offset 48 twice.");
    for _ in 0..2 {
        encdr.set_led_in_group(device, "mixer", "mixer_snap", encdr::LedValue::Bright);
        thread::sleep(Duration::from_secs(2));
        encdr.set_led_in_group(device, "mixer", "mixer_snap", encdr::LedValue::Off);
        thread::sleep(Duration::from_secs(1));
    }
    if snap_only {
        eprintln!("Snap-only probe complete; the LED is off.");
        return Ok(());
    }

    eprintln!("Four VU groups will light in order, 0 through 3.");
    eprintln!(
        "Each group is held for 2 seconds, with a half-second gap. Watch which channel lights."
    );
    thread::sleep(Duration::from_secs(2));

    let mut values = [0u8; 44];
    for group in 0..4 {
        values.fill(0);
        values[group * 11..(group + 1) * 11].fill(0x7f);
        eprintln!(
            "VU group {group}: mixer offsets {}–{}",
            group * 11,
            group * 11 + 10
        );
        encdr.set_led_strip_in_group(device, "mixer", "mixer_vu_probe", &values);
        thread::sleep(Duration::from_secs(2));
    }

    values.fill(0);
    encdr.set_led_strip_in_group(device, "mixer", "mixer_vu_probe", &values);
    thread::sleep(Duration::from_millis(500));
    eprintln!("Probe complete; VU probe LEDs cleared.");
    Ok(())
}
