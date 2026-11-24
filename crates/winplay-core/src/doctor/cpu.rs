use std::sync::LazyLock;

use regex::Regex;

static PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    include_str!("../../data/win11-cpus.txt")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| Regex::new(l).ok())
        .collect()
});

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CpuInfo {
    pub model: String,
    pub flags: Vec<String>,
}

impl CpuInfo {
    /// Lê o primeiro processador do `/proc/cpuinfo`.
    pub fn parse(text: &str) -> Self {
        let field = |name: &str| {
            text.lines()
                .filter_map(|l| l.split_once(':'))
                .find(|(k, _)| k.trim() == name)
                .map(|(_, v)| v.trim().to_string())
        };
        Self {
            model: field("model name").unwrap_or_else(|| "processador desconhecido".into()),
            flags: field("flags")
                .unwrap_or_default()
                .split_whitespace()
                .map(str::to_string)
                .collect(),
        }
    }
}

pub fn cpu_supported(model: &str) -> bool {
    PATTERNS.iter().any(|re| re.is_match(model))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_patterns_compile() {
        let lines = include_str!("../../data/win11-cpus.txt")
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.trim().starts_with('#'))
            .count();
        assert_eq!(PATTERNS.len(), lines);
    }

    #[test]
    fn known_models() {
        for ok in [
            "AMD Ryzen 7 5700X3D 8-Core Processor",
            "AMD Ryzen 5 2600 Six-Core Processor",
            "AMD Ryzen 9 7950X 16-Core Processor",
            "AMD Ryzen AI 9 HX 370 w/ Radeon 890M",
            "Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz",
            "Intel(R) Core(TM) i5-10400F CPU @ 2.90GHz",
            "Intel(R) Core(TM) i7-1165G7 @ 2.80GHz",
            "Intel(R) Core(TM) i9-14900K",
            "Intel(R) Core(TM) Ultra 7 155H",
        ] {
            assert!(cpu_supported(ok), "{ok}");
        }
        for no in [
            "AMD Ryzen 7 1700 Eight-Core Processor",
            "Intel(R) Core(TM) i7-7700K CPU @ 4.20GHz",
            "Intel(R) Core(TM) i7 CPU 920 @ 2.67GHz",
            "Intel(R) Core(TM) i5-2500K CPU @ 3.30GHz",
            "QEMU Virtual CPU version 2.5+",
        ] {
            assert!(!cpu_supported(no), "{no}");
        }
    }
}
