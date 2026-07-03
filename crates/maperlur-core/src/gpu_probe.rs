use std::process::Command;

use anyhow::bail;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuProbeReport {
    pub text: String,
}

pub fn run_gpu_probe() -> anyhow::Result<GpuProbeReport> {
    let output = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            probe_script(),
        ])
        .output()?;

    let mut text = String::new();
    text.push_str("MaperLur GPU probe (read-only)\n\n");
    text.push_str(&String::from_utf8_lossy(&output.stdout));
    if !output.stderr.is_empty() {
        text.push_str("\nPowerShell stderr\n-----------------\n");
        text.push_str(&String::from_utf8_lossy(&output.stderr));
    }

    if !output.status.success() {
        bail!("PowerShell GPU probe exited with {}", output.status);
    }

    Ok(GpuProbeReport { text })
}

pub fn gpu_probe_script() -> &'static str {
    probe_script()
}

fn probe_script() -> &'static str {
    r#"
$ErrorActionPreference = "Continue"
Write-Host "Video controllers"
Write-Host "-----------------"
Get-CimInstance Win32_VideoController |
  Select-Object Name, AdapterCompatibility, AdapterRAM, DriverVersion, VideoProcessor, CurrentHorizontalResolution, CurrentVerticalResolution |
  Format-List

Write-Host ""
Write-Host "Hyper-V feature"
Write-Host "---------------"
$feature = Get-CimInstance Win32_OptionalFeature -Filter "Name='Microsoft-Hyper-V-All'" -ErrorAction SilentlyContinue
if ($null -eq $feature) {
  Write-Host "Microsoft-Hyper-V-All optional feature was not reported."
} else {
  $feature | Select-Object Name, InstallState | Format-List
}

Write-Host ""
Write-Host "GPU partitioning"
Write-Host "----------------"
$gpuPartitionCommand = Get-Command Get-VMHostPartitionableGpu -ErrorAction SilentlyContinue
if ($null -eq $gpuPartitionCommand) {
  Write-Host "Get-VMHostPartitionableGpu is not available. The Hyper-V PowerShell module may be missing, disabled, or unsupported on this edition."
} else {
  try {
    $partitionable = Get-VMHostPartitionableGpu -ErrorAction Stop
    if ($null -eq $partitionable) {
      Write-Host "No partitionable GPUs were reported."
    } else {
      $partitionable | Format-List *
    }
  } catch {
    Write-Host ("Get-VMHostPartitionableGpu failed: " + $_.Exception.Message)
  }
}

Write-Host ""
Write-Host "Notes"
Write-Host "-----"
Write-Host "GPU-P support depends on Windows edition, Hyper-V, IOMMU/SR-IOV firmware settings, WDDM drivers, and vendor support."
"#
}

#[cfg(test)]
mod tests {
    use super::gpu_probe_script;

    #[test]
    fn probe_script_checks_partitionable_gpu_command() {
        let script = gpu_probe_script();

        assert!(script.contains("Get-VMHostPartitionableGpu"));
        assert!(script.contains("Win32_VideoController"));
        assert!(script.contains("Microsoft-Hyper-V-All"));
    }
}
