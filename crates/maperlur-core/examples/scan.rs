fn main() -> anyhow::Result<()> {
    let snapshot = maperlur_core::scan_devices()?;

    println!("Input devices: {}", snapshot.input_devices.len());
    for device in &snapshot.input_devices {
        println!("- [{}] {}", device.kind.label(), device.name);
        if let Some(raw_path) = &device.raw_path {
            println!("  {raw_path}");
        }
    }

    println!("Displays: {}", snapshot.displays.len());
    for display in &snapshot.displays {
        println!("- {}", display.name);
    }

    Ok(())
}
