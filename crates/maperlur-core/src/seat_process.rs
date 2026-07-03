use crate::DisplayBounds;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeatProcessLaunchRequest {
    pub command_line: String,
    pub seat_id: String,
    pub seat_name: String,
    pub display_bounds: Option<DisplayBounds>,
}

pub struct SeatProcess {
    process_id: u32,
    platform: PlatformSeatProcess,
}

impl SeatProcess {
    pub(crate) fn new(process_id: u32, platform: PlatformSeatProcess) -> Self {
        Self {
            process_id,
            platform,
        }
    }

    pub fn process_id(&self) -> u32 {
        self.process_id
    }

    pub fn try_exit_code(&mut self) -> anyhow::Result<Option<u32>> {
        self.platform.try_exit_code()
    }

    pub fn terminate_and_wait(&mut self) -> anyhow::Result<Option<u32>> {
        self.platform.terminate_and_wait()
    }

    pub fn wait_exit_code(&mut self) -> anyhow::Result<Option<u32>> {
        self.platform.wait_exit_code()
    }
}

pub fn launch_seat_process(request: &SeatProcessLaunchRequest) -> anyhow::Result<SeatProcess> {
    if request.command_line.trim().is_empty() {
        anyhow::bail!("launch command is empty");
    }

    #[cfg(windows)]
    {
        crate::windows_process::launch_seat_process(request)
    }

    #[cfg(not(windows))]
    {
        launch_seat_process_fallback(request)
    }
}

#[cfg(windows)]
pub(crate) type PlatformSeatProcess = crate::windows_process::WindowsSeatProcess;

#[cfg(not(windows))]
pub(crate) struct PlatformSeatProcess {
    child: std::process::Child,
}

#[cfg(not(windows))]
impl PlatformSeatProcess {
    fn try_exit_code(&mut self) -> anyhow::Result<Option<u32>> {
        Ok(self
            .child
            .try_wait()?
            .and_then(|status| status.code())
            .map(|code| code as u32))
    }

    fn terminate_and_wait(&mut self) -> anyhow::Result<Option<u32>> {
        self.child.kill()?;
        Ok(self.child.wait()?.code().map(|code| code as u32))
    }

    fn wait_exit_code(&mut self) -> anyhow::Result<Option<u32>> {
        Ok(self.child.wait()?.code().map(|code| code as u32))
    }
}

#[cfg(not(windows))]
fn launch_seat_process_fallback(request: &SeatProcessLaunchRequest) -> anyhow::Result<SeatProcess> {
    use std::process::Command;

    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg(&request.command_line)
        .env("MAPERLUR_SEAT_ID", &request.seat_id)
        .env("MAPERLUR_SEAT_NAME", &request.seat_name);

    if let Some(bounds) = request.display_bounds {
        command
            .env("MAPERLUR_DISPLAY_X", bounds.x.to_string())
            .env("MAPERLUR_DISPLAY_Y", bounds.y.to_string())
            .env("MAPERLUR_DISPLAY_WIDTH", bounds.width.to_string())
            .env("MAPERLUR_DISPLAY_HEIGHT", bounds.height.to_string());
    }

    let child = command.spawn()?;
    let process_id = child.id();
    Ok(SeatProcess::new(process_id, PlatformSeatProcess { child }))
}
