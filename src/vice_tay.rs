//! Managed equivalent of the normal hardware selection in Vice-Tay's play script.
//! Keep PalmVI in charge of launching, save folders, and user overrides.

use std::collections::BTreeMap;
use std::path::Path;

pub(crate) const PRESERVED_ENV: &[&str] = &[
    "VICTORY_CONFIG",
    "VICTORY_GAME_DIR",
    "VICTORY_CACHE_DIR",
    "VICTORY_DATA_DIR",
    "VICTORY_FIDELITYFX_DIR",
    "VICTORY_FFX_FG_DIR",
    "VICTORY_DLSS_DIR",
    "VICTORY_BCPACK_TABLES",
];

// These anchors distinguish the normal auto-hardware contract from unrelated
// scripts named play.ps1. Whitespace and trailing comment edits are harmless.
const CONTRACT: &[&str] = &[
    "$settings = @{",
    "][string]$Machine = 'auto',",
    "][string]$Console = 'series-x',",
    "][string]$Build = 'diag',",
    "$Machine = if ($hasNvidia) { '4090' } else { '7900xtx' }",
    "$nvidiaControllers.Count -eq 1 -and",
    "-not $More.ContainsKey('VICTORY_D3D12_ADAPTER')",
    "function Get-AutoNvidiaSettings([int]$CardGb, [int]$Cores, [bool]$Safe)",
    "if ($Cores -le 8) { $adds.VICTORY_PIPELINE_WORKERS = '3' }",
    "if (-not $Safe -and $CardGb -ge 10 -and $CardGb -lt 20)",
    "$adds.VICTORY_CARD_RESERVE_BUDGETS = '1'",
    "$adds.VICTORY_CARD_BUFFERS_MIN_KB = '64'; $adds.VICTORY_CARD_BUFFERS_MB = '1536'",
    "$adds.VICTORY_CARD_WINDOWS_MB = '1024'",
    "if ($CardGb -ge 15) { $adds.VICTORY_WINDOWS_BAR_MB = '4096' }",
    "$settings.VICTORY_MAP_THREADS = '1'; $settings.VICTORY_CARD_AWAKE = '1'",
    "$record, $update, $land = 12, 8, 6",
    "$coreCount = [math]::Min(8, [Environment]::ProcessorCount)",
    "$coreCount = [math]::Min($coreCount, [Environment]::ProcessorCount)",
    "if ($coreCount -le 6)",
    "$record, $update, $land = $coreCount, [math]::Min(4, $coreCount), [math]::Min(3, $coreCount)",
    "elseif ($coreCount -lt 16)",
    "$record, $update, $land = [math]::Min(8, $coreCount), 6, 4",
    "$settings.VICTORY_MAP_THREADS = 'auto'",
    "$settings.VICTORY_PLACED_ORDER = '1'",
    "$settings.VICTORY_PLACED_FILL_REDIRECT = '1'",
    "$settings.VICTORY_THIN = '1'; $settings.VICTORY_JOIN_PARTS = '8'; $settings.VICTORY_UPLOAD_AHEAD = '1'",
    "$settings.VICTORY_INDIRECT_BATCH = '2'",
    "if (-not $Windowed) { $settings.VICTORY_FULLSCREEN = '1' }",
    "if (-not $NoPanel) { $settings.VICTORY_PANEL = '1' }",
    "& $victory shaders --if-needed $source",
    "& $victory warm --used",
    "& $victory run $Exe --console $Console --execute",
];

const BASE: [(&str, &str); 12] = [
    ("VICTORY_TEXTURE_NO_WAIT", "1"),
    ("VICTORY_RELAY", "2"),
    ("VICTORY_WIDE_BACK", "1"),
    ("VICTORY_CARD_REHASH_RUNS", "1"),
    ("VICTORY_JOIN_COPIES", "1"),
    ("VICTORY_INDIRECT_WINDOW", "1"),
    ("VICTORY_RELAY_COPY", "1"),
    ("VICTORY_CARD_STEPS", "2"),
    ("VICTORY_TITLE_PRIORITIES", "0"),
    ("VICTORY_SHOW_AFTER", "1"),
    ("VICTORY_AMBIENT", "0.8"),
    ("VICTORY_D3D12_DRED", "faults"),
];

fn compact(line: &str) -> String {
    line.split('#')
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase()
}

fn supports_script(script: &str) -> bool {
    let lines: Vec<_> = script.lines().map(compact).collect();
    let Some(start) = lines.iter().position(|line| line == "$settings=@{") else {
        return false;
    };
    let base: Vec<_> = lines[start + 1..]
        .iter()
        .take_while(|line| *line != "}")
        .flat_map(|line| line.split(';'))
        .filter(|setting| !setting.is_empty())
        .collect();
    base.len() == BASE.len()
        && BASE.iter().all(|(key, value)| {
            base.contains(&format!("{}='{value}'", key.to_ascii_lowercase()).as_str())
        })
        && CONTRACT.iter().all(|line| {
            let expected = compact(line);
            lines.iter().any(|candidate| candidate.contains(&expected))
        })
}

pub(crate) fn supported(root: &Path) -> bool {
    std::fs::read_to_string(root.join("scripts/play.ps1"))
        .is_ok_and(|script| supports_script(&script))
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Hardware {
    pub nvidia_count: usize,
    pub nvidia_vram_bytes: Option<u64>,
    pub physical_cores: Option<usize>,
    pub logical_cores: usize,
}

pub(crate) fn defaults(
    hardware: Hardware,
    adapter_override: bool,
) -> BTreeMap<&'static str, String> {
    let mut settings: BTreeMap<_, _> = BASE
        .into_iter()
        .chain([
            ("VICTORY_THIN", "1"),
            ("VICTORY_JOIN_PARTS", "8"),
            ("VICTORY_UPLOAD_AHEAD", "1"),
            ("VICTORY_INDIRECT_BATCH", "2"),
            ("VICTORY_FULLSCREEN", "1"),
            ("VICTORY_PANEL", "1"),
        ])
        .map(|(key, value)| (key, value.to_owned()))
        .collect();

    if hardware.nvidia_count == 0 {
        settings.insert("VICTORY_MAP_THREADS", "1".into());
        settings.insert("VICTORY_CARD_AWAKE", "1".into());
        return settings;
    }

    let logical = hardware.logical_cores.max(1);
    let cores = hardware
        .physical_cores
        .filter(|&cores| cores > 0)
        .unwrap_or(logical.min(8))
        .min(logical);
    let (record, update, land) = match cores {
        ..=6 => (cores, 4.min(cores), 3.min(cores)),
        7..=15 => (8.min(cores), 6, 4),
        _ => (12, 8, 6),
    };
    settings.extend([
        ("VICTORY_THIN_THREADS", record.to_string()),
        ("VICTORY_UNDER_THREADS", update.to_string()),
        ("VICTORY_LAND_THREADS", land.to_string()),
        ("VICTORY_MAP_THREADS", "auto".into()),
        ("VICTORY_PLACED_ORDER", "1".into()),
        ("VICTORY_PLACED_FILL_REDIRECT", "1".into()),
    ]);
    if cores <= 8 {
        settings.insert("VICTORY_PIPELINE_WORKERS", "3".into());
    }

    // The script guards the budget with the adapter count and skips it for a
    // manual adapter selection. Its PowerShell Math.Round uses ties-to-even.
    let gib = hardware.nvidia_vram_bytes.map_or(0, |bytes| {
        (bytes as f64 / (1u64 << 30) as f64).round_ties_even() as u64
    });
    if hardware.nvidia_count == 1 && !adapter_override && (10..20).contains(&gib) {
        settings.extend([
            ("VICTORY_CARD_RESERVE_BUDGETS", "1".into()),
            ("VICTORY_CARD_BUFFERS_MIN_KB", "64".into()),
            ("VICTORY_CARD_BUFFERS_MB", "1536".into()),
            ("VICTORY_CARD_WINDOWS_MB", "1024".into()),
        ]);
        if gib >= 15 {
            settings.insert("VICTORY_WINDOWS_BAR_MB", "4096".into());
        }
    }
    settings
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nvidia(cores: usize, gib: u64) -> Hardware {
        Hardware {
            nvidia_count: 1,
            nvidia_vram_bytes: Some(gib << 30),
            physical_cores: Some(cores),
            logical_cores: cores * 2,
        }
    }

    #[test]
    fn detects_only_the_known_auto_hardware_script() {
        let base = BASE
            .map(|(key, value)| format!("  {key} = '{value}'"))
            .join(";\r\n");
        let script = format!(
            "$settings = @{{\r\n{base}\r\n}}\r\n{}",
            CONTRACT.join("\r\n   ")
        );
        assert!(supports_script(&script));
        assert!(supports_script(&script.replace("= 'auto'", "=   'auto'")));
        assert!(!supports_script(&script.replace("-ge 10", "-ge 8")));
        assert!(!supports_script(
            &script.replace("VICTORY_RELAY = '2'", "VICTORY_RELAY = '1'")
        ));
        assert!(!supports_script(
            &script
                .lines()
                .map(|line| format!("# {line}"))
                .collect::<Vec<_>>()
                .join("\n")
        ));
        assert!(!supports_script(
            "$settings = @{ VICTORY_FULLSCREEN = '1' }"
        ));
    }

    #[test]
    fn applies_non_nvidia_defaults_without_budgets_or_worker_overrides() {
        let env = defaults(Hardware::default(), false);
        assert_eq!(env["VICTORY_MAP_THREADS"], "1");
        assert_eq!(env["VICTORY_CARD_AWAKE"], "1");
        assert_eq!(env["VICTORY_PANEL"], "1");
        assert_eq!(env["VICTORY_FULLSCREEN"], "1");
        assert_eq!(env["VICTORY_RELAY"], "2");
        assert!(!env.contains_key("VICTORY_THIN_THREADS"));
        assert!(!env.contains_key("VICTORY_CARD_RESERVE_BUDGETS"));
    }

    #[test]
    fn sizes_workers_to_physical_cores_and_logical_availability() {
        let cases = [
            (nvidia(2, 8), ["2", "2", "2"], true),
            (nvidia(6, 8), ["6", "4", "3"], true),
            (nvidia(7, 8), ["7", "6", "4"], true),
            (nvidia(8, 8), ["8", "6", "4"], true),
            (nvidia(12, 8), ["8", "6", "4"], false),
            (nvidia(16, 8), ["12", "8", "6"], false),
            (
                Hardware {
                    physical_cores: None,
                    ..nvidia(16, 8)
                },
                ["8", "6", "4"],
                true,
            ),
            (
                Hardware {
                    logical_cores: 4,
                    ..nvidia(16, 8)
                },
                ["4", "4", "3"],
                true,
            ),
        ];
        for (hardware, expected, three_workers) in cases {
            let env = defaults(hardware, false);
            assert_eq!(
                [
                    env["VICTORY_THIN_THREADS"].as_str(),
                    env["VICTORY_UNDER_THREADS"].as_str(),
                    env["VICTORY_LAND_THREADS"].as_str(),
                ],
                expected
            );
            assert_eq!(env["VICTORY_MAP_THREADS"], "auto");
            assert_eq!(
                env.get("VICTORY_PIPELINE_WORKERS").map(String::as_str),
                three_workers.then_some("3")
            );
        }
    }

    #[test]
    fn memory_budget_requires_one_unambiguous_nvidia_adapter_and_10_to_19_gib() {
        for (gib, budget, bar) in [
            (8, false, false),
            (10, true, false),
            (14, true, false),
            (15, true, true),
            (19, true, true),
            (20, false, false),
            (24, false, false),
        ] {
            let env = defaults(nvidia(8, gib), false);
            assert_eq!(
                env.get("VICTORY_CARD_BUFFERS_MB").map(String::as_str),
                budget.then_some("1536")
            );
            assert_eq!(
                env.get("VICTORY_CARD_WINDOWS_MB").map(String::as_str),
                budget.then_some("1024")
            );
            assert_eq!(
                env.get("VICTORY_WINDOWS_BAR_MB").map(String::as_str),
                bar.then_some("4096")
            );
        }
        for (hardware, explicit_adapter) in [
            (nvidia(8, 16), true),
            (
                Hardware {
                    nvidia_count: 2,
                    ..nvidia(8, 16)
                },
                false,
            ),
            (
                Hardware {
                    nvidia_vram_bytes: None,
                    ..nvidia(8, 16)
                },
                false,
            ),
        ] {
            assert!(
                !defaults(hardware, explicit_adapter).contains_key("VICTORY_CARD_RESERVE_BUDGETS")
            );
        }
    }
}
