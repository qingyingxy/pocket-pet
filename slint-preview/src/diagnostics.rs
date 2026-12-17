use super::*;

pub(super) fn isolated() -> bool {
    std::env::args().any(|arg| matches!(arg.as_str(), "--snapshot" | "--benchmark"))
}

// Test input is sent directly to Slint. Ignore real keyboard/IME and pointer
// events in the recording window, where they could enter an exported fixture.
pub(super) fn external_input(event: &winit::event::WindowEvent) -> bool {
    use winit::event::WindowEvent::*;
    matches!(
        event,
        KeyboardInput { .. }
            | ModifiersChanged(_)
            | Ime(_)
            | MouseInput { .. }
            | MouseWheel { .. }
            | Touch(_)
            | Focused(_)
    )
}

pub(super) fn argument(name: &str) -> Result<Option<String>> {
    let args: Vec<_> = std::env::args().collect();
    if let Some(at) = args.iter().position(|a| a == name) {
        let value = args
            .get(at + 1)
            .filter(|v| !v.starts_with("--"))
            .ok_or_else(|| format!("{name} 缺少参数"))?;
        Ok(Some(value.clone()))
    } else {
        Ok(None)
    }
}

// run() validates this argument before any window/diagnostic callback starts.
pub(super) fn preview_dir() -> PathBuf {
    argument("--snapshot-output")
        .ok()
        .flatten()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("preview-output"))
}
