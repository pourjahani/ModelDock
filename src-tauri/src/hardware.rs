use crate::paths::{drive_prefix, sanitize_id};
use crate::types::{CompatibilityReport, DriveInfo, FitVerdict, GpuInfo, HardwareProfile};
use regex::Regex;
use std::process::Command;
use sysinfo::{Disks, System};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn detect_hardware() -> HardwareProfile {
    let mut sys = System::new_all();
    sys.refresh_memory();

    let hostname = System::host_name().unwrap_or_else(|| "Windows-PC".to_string());
    let os_version = System::long_os_version().unwrap_or_else(|| "Windows".to_string());
    let cpu_brand = sys
        .cpus()
        .first()
        .map(|c| c.brand().trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "x86_64 CPU".to_string());
    let cpu_cores = sys.cpus().len().max(1);
    let ram_total_gb = round1(sys.total_memory() as f64 / 1_073_741_824.0);
    let ram_available_gb = round1(sys.available_memory() as f64 / 1_073_741_824.0);

    let mut gpus = detect_nvidia_gpus();
    if gpus.is_empty() {
        gpus = detect_dxgi_gpus();
    }

    let primary_vram_mb = gpus.iter().map(|g| g.vram_total_mb).max().unwrap_or(0);
    let primary_vram_gb = round1(primary_vram_mb as f64 / 1024.0);
    let has_cuda = gpus.iter().any(|g| g.vendor.eq_ignore_ascii_case("NVIDIA"));

    let recommended_torch_backend = select_torch_backend(&gpus);

    let (recommended_comfy_flag, tier_label) = if !has_cuda && primary_vram_gb < 4.0 {
        ("--cpu".to_string(), "CPU Only".to_string())
    } else if primary_vram_gb >= 20.0 {
        ("--normalvram".to_string(), format!("{:.0} GB Tier", primary_vram_gb.round()))
    } else if primary_vram_gb >= 12.0 {
        ("--normalvram".to_string(), format!("{:.0} GB Tier", primary_vram_gb.round()))
    } else if primary_vram_gb >= 6.0 {
        ("--lowvram".to_string(), format!("{:.0} GB Tier", primary_vram_gb.round()))
    } else {
        ("--lowvram".to_string(), "Low VRAM".to_string())
    };

    let drives = detect_drives();

    HardwareProfile {
        machine_id: sanitize_id(&hostname),
        hostname,
        os_version,
        cpu_brand,
        cpu_cores,
        ram_total_gb,
        ram_available_gb,
        gpus,
        primary_vram_gb,
        has_cuda,
        recommended_torch_backend,
        recommended_comfy_flag,
        tier_label,
        drives,
    }
}

pub fn detect_drives() -> Vec<DriveInfo> {
    let disks = Disks::new_with_refreshed_list();
    let mut out = Vec::new();
    for d in disks.list() {
        let total = d.total_space();
        if total == 0 {
            continue;
        }
        let free = d.available_space();
        let mount = d.mount_point().to_string_lossy().to_string();
        let name = if mount.len() >= 2 && mount.as_bytes()[1] == b':' {
            format!("{}\\", &mount[..2])
        } else {
            mount.clone()
        };
        if out.iter().any(|x: &DriveInfo| x.name == name) {
            continue;
        }
        out.push(DriveInfo {
            name,
            mount_point: mount,
            free_bytes: free,
            total_bytes: total,
            free_gb: round1(free as f64 / 1_073_741_824.0),
            total_gb: round1(total as f64 / 1_073_741_824.0),
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn detect_nvidia_gpus() -> Vec<GpuInfo> {
    let mut cmd = Command::new("nvidia-smi");
    cmd.args([
        "--query-gpu=name,memory.total,memory.free,driver_version,compute_cap",
        "--format=csv,noheader,nounits",
    ]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = match cmd.output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).to_string(),
        _ => return Vec::new(),
    };

    let cuda_version = detect_cuda_version_header();
    let mut gpus = Vec::new();
    for line in output.lines() {
        let parts: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
        if parts.len() >= 4 {
            let vram_total = parts[1].parse::<u64>().unwrap_or(0);
            let vram_free = parts[2].parse::<u64>().ok();
            let driver = Some(parts[3].to_string()).filter(|s| !s.is_empty());
            let cc = parts.get(4).map(|s| s.to_string()).filter(|s| !s.is_empty());
            gpus.push(GpuInfo {
                name: parts[0].to_string(),
                vendor: "NVIDIA".to_string(),
                vram_total_mb: vram_total,
                vram_free_mb: vram_free,
                driver_version: driver,
                cuda_version: cuda_version.clone(),
                compute_cap: cc,
                source: "nvidia-smi".to_string(),
            });
        }
    }
    gpus
}

fn parse_major_minor(version: &str) -> Option<(u32, u32)> {
    let mut parts = version.trim().split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    Some((major, minor))
}

pub fn select_torch_backend(gpus: &[GpuInfo]) -> String {
    let nvidia_gpus: Vec<&GpuInfo> = gpus
        .iter()
        .filter(|g| g.vendor.eq_ignore_ascii_case("NVIDIA"))
        .collect();
    if !nvidia_gpus.is_empty() {
        let supports_cu130 = nvidia_gpus.iter().any(|g| {
            let arch_ok = g
                .compute_cap
                .as_deref()
                .and_then(parse_major_minor)
                .map(|(maj, min)| (maj, min) >= (7, 5))
                .unwrap_or(false);
            let cuda_ok = g
                .cuda_version
                .as_deref()
                .and_then(parse_major_minor)
                .map(|(maj, _)| maj >= 13)
                .unwrap_or(false);
            let driver_ok = g
                .driver_version
                .as_deref()
                .and_then(parse_major_minor)
                .map(|(maj, _)| maj >= 580)
                .unwrap_or(false);
            arch_ok && (cuda_ok || driver_ok)
        });
        return if supports_cu130 {
            "cu130".to_string()
        } else {
            "cu128".to_string()
        };
    }
    if gpus.iter().any(|g| g.vendor.eq_ignore_ascii_case("AMD")) {
        "rocm".to_string()
    } else {
        "cpu".to_string()
    }
}

fn detect_cuda_version_header() -> Option<String> {
    let mut cmd = Command::new("nvidia-smi");
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let output = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let re = Regex::new(r"CUDA(?: UMD)? Version:\s*([0-9.]+)").ok()?;
    re.captures(&text).map(|c| c[1].to_string())
}

#[cfg(windows)]
fn detect_dxgi_gpus() -> Vec<GpuInfo> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};

    let mut out = Vec::new();
    unsafe {
        let factory: IDXGIFactory1 = match CreateDXGIFactory1() {
            Ok(f) => f,
            Err(_) => return out,
        };
        let mut idx = 0u32;
        while let Ok(adapter) = factory.EnumAdapters1(idx) {
            idx += 1;
            let desc = match adapter.GetDesc1() {
                Ok(d) => d,
                Err(_) => continue,
            };
            if (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
                continue;
            }
            let len = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..len]).trim().to_string();
            let vram_mb = (desc.DedicatedVideoMemory as u64) / (1024 * 1024);
            let vendor = match desc.VendorId {
                0x10DE => "NVIDIA",
                0x1002 => "AMD",
                0x8086 => "Intel",
                _ => "Unknown",
            }
            .to_string();
            out.push(GpuInfo {
                name,
                vendor,
                vram_total_mb: vram_mb,
                vram_free_mb: None,
                driver_version: None,
                cuda_version: None,
                compute_cap: None,
                source: "dxgi".to_string(),
            });
        }
    }
    out
}

#[cfg(not(windows))]
fn detect_dxgi_gpus() -> Vec<GpuInfo> {
    Vec::new()
}

pub fn evaluate_compatibility(
    download_bytes: u64,
    estimated_vram_gb: f64,
    hw: &HardwareProfile,
    target_path: Option<&str>,
) -> CompatibilityReport {
    let download_gb = round1(download_bytes as f64 / 1_073_741_824.0);
    let required_disk_gb = round1(download_gb + (download_gb * 0.12).max(1.0).min(6.0));

    let drive_key = target_path.and_then(drive_prefix);
    let matched_drive = drive_key
        .as_ref()
        .and_then(|k| hw.drives.iter().find(|d| d.name.eq_ignore_ascii_case(k)));
    let target_drive_free_gb = matched_drive.map(|d| d.free_gb);
    let disk_sufficient = target_drive_free_gb
        .map(|free| free >= required_disk_gb)
        .unwrap_or(true);

    let mut reasons = Vec::new();
    let mut recommended_flags = Vec::new();

    let (verdict, verdict_label) = if !hw.has_cuda && hw.primary_vram_gb < 4.0 {
        reasons.push("No CUDA-capable GPU detected; inference will fall back to CPU or slower paths.".to_string());
        recommended_flags.push("--cpu".to_string());
        (FitVerdict::CpuOnly, "CPU Only".to_string())
    } else if estimated_vram_gb <= hw.primary_vram_gb {
        reasons.push(format!(
            "Estimated {:.1} GB peak VRAM fits inside your {:.1} GB GPU.",
            estimated_vram_gb, hw.primary_vram_gb
        ));
        recommended_flags.push("--normalvram".to_string());
        (FitVerdict::FitsGpu, "Fits GPU".to_string())
    } else if estimated_vram_gb <= hw.primary_vram_gb + 2.5 {
        reasons.push(format!(
            "Estimated {:.1} GB peak VRAM slightly exceeds {:.1} GB; use offloading / low-VRAM flags.",
            estimated_vram_gb, hw.primary_vram_gb
        ));
        recommended_flags.push("--lowvram".to_string());
        (FitVerdict::TightOffload, "Tight / Offload".to_string())
    } else {
        reasons.push(format!(
            "Estimated {:.1} GB peak VRAM exceeds {:.1} GB GPU. Pick a quantized GGUF/NF4 build or offload to RAM.",
            estimated_vram_gb, hw.primary_vram_gb
        ));
        recommended_flags.push("--lowvram".to_string());
        (FitVerdict::ExceedsVram, "Exceeds VRAM".to_string())
    };

    if !disk_sufficient {
        if let (Some(drv), Some(free)) = (&drive_key, target_drive_free_gb) {
            reasons.push(format!(
                "Low disk space on {drv}: {free:.1} GB free, {required_disk_gb:.1} GB recommended (includes headroom)."
            ));
        }
    }

    CompatibilityReport {
        estimated_vram_gb: round1(estimated_vram_gb),
        download_gb,
        required_disk_gb,
        target_drive: drive_key,
        target_drive_free_gb,
        disk_sufficient,
        verdict,
        verdict_label,
        recommended_flags,
        reasons,
    }
}

pub fn estimate_vram_gb(size_bytes: u64, precision_hint: Option<&str>) -> f64 {
    let base_gb = size_bytes as f64 / 1_073_741_824.0;
    if base_gb <= 0.05 {
        return 0.5;
    }
    let multiplier = match precision_hint.unwrap_or("").to_ascii_lowercase().as_str() {
        "q4" | "q4_k_m" | "q4_k_s" | "q4_0" | "nf4" => 1.25,
        "q5" | "q5_k_m" | "q5_k_s" | "q6_k" => 1.22,
        "q8" | "q8_0" | "fp8" | "int8" => 1.18,
        "bf16" | "fp16" => 1.15,
        _ => 1.20,
    };
    round1((base_gb * multiplier).max(1.0))
}

pub fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mock_hw(vram_gb: f64, has_cuda: bool, free_gb: f64) -> HardwareProfile {
        HardwareProfile {
            machine_id: "test".into(),
            hostname: "TEST".into(),
            os_version: "Windows 11".into(),
            cpu_brand: "Test CPU".into(),
            cpu_cores: 8,
            ram_total_gb: 32.0,
            ram_available_gb: 24.0,
            gpus: vec![],
            primary_vram_gb: vram_gb,
            has_cuda,
            recommended_torch_backend: if has_cuda { "cu128".into() } else { "cpu".into() },
            recommended_comfy_flag: if vram_gb >= 12.0 { "--normalvram".into() } else { "--lowvram".into() },
            tier_label: "test".into(),
            drives: vec![DriveInfo {
                name: "J:\\".into(),
                mount_point: "J:\\".into(),
                free_bytes: (free_gb * 1_073_741_824.0) as u64,
                total_bytes: (500.0 * 1_073_741_824.0) as u64,
                free_gb,
                total_gb: 500.0,
            }],
        }
    }

    #[test]
    fn compatibility_handles_3070_vs_4090_vs_cpu() {
        let hw_3070 = mock_hw(8.0, true, 42.3);
        let hw_4090 = mock_hw(24.0, true, 400.0);
        let hw_cpu = mock_hw(0.0, false, 100.0);

        let r_bf16_3070 = evaluate_compatibility(38_000_000_000, 40.0, &hw_3070, Some("J:\\AI"));
        assert_eq!(r_bf16_3070.verdict, FitVerdict::ExceedsVram);
        assert!(!r_bf16_3070.disk_sufficient || r_bf16_3070.required_disk_gb <= 42.3);

        let r_q4_3070 = evaluate_compatibility(6_000_000_000, 7.6, &hw_3070, Some("J:\\AI"));
        assert_eq!(r_q4_3070.verdict, FitVerdict::FitsGpu);

        let r_fp8_4090 = evaluate_compatibility(21_000_000_000, 22.0, &hw_4090, Some("J:\\AI"));
        assert_eq!(r_fp8_4090.verdict, FitVerdict::FitsGpu);

        let r_cpu = evaluate_compatibility(6_000_000_000, 7.6, &hw_cpu, Some("J:\\AI"));
        assert_eq!(r_cpu.verdict, FitVerdict::CpuOnly);
    }

    #[test]
    fn selects_cu130_only_for_turing_plus_with_cuda13_driver() {
        let gpu = |vendor: &str, driver: Option<&str>, cuda: Option<&str>, cc: Option<&str>| GpuInfo {
            name: "Test GPU".into(),
            vendor: vendor.into(),
            vram_total_mb: 8192,
            vram_free_mb: None,
            driver_version: driver.map(str::to_string),
            cuda_version: cuda.map(str::to_string),
            compute_cap: cc.map(str::to_string),
            source: "test".into(),
        };

        assert_eq!(select_torch_backend(&[gpu("NVIDIA", Some("621.47"), Some("13.5"), Some("8.6"))]), "cu130");
        assert_eq!(select_torch_backend(&[gpu("NVIDIA", Some("580.65"), None, Some("7.5"))]), "cu130");
        assert_eq!(select_torch_backend(&[gpu("NVIDIA", Some("566.36"), Some("12.7"), Some("8.6"))]), "cu128");
        assert_eq!(select_torch_backend(&[gpu("NVIDIA", Some("621.47"), Some("13.5"), Some("6.1"))]), "cu128");
        assert_eq!(select_torch_backend(&[gpu("AMD", None, None, None)]), "rocm");
        assert_eq!(select_torch_backend(&[gpu("Intel", None, None, None)]), "cpu");
    }
}
