#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopLaunchRequest {
    pub desktop_name: String,
    pub command_line: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopLaunchResult {
    pub desktop_name: String,
    pub process_id: u32,
    pub thread_id: u32,
}

pub fn launch_on_desktop(request: &DesktopLaunchRequest) -> anyhow::Result<DesktopLaunchResult> {
    #[cfg(windows)]
    {
        crate::windows_desktop::launch_on_desktop(request)
    }

    #[cfg(not(windows))]
    {
        let _ = request;
        anyhow::bail!("Windows desktop launching is only available on Windows")
    }
}
