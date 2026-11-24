//! Leitura do `efibootmgr` (a saída não é traduzida; o comando roda com `LC_ALL=C`).

use serde::Serialize;

use crate::exec::Cmd;

pub fn command() -> Cmd {
    Cmd::probe("efibootmgr", Vec::<String>::new())
}

/// Com `-v`, para ver o caminho do dispositivo de cada entrada.
pub fn verbose_command() -> Cmd {
    Cmd::probe("efibootmgr", ["-v"])
}

/// Carregador do Windows Boot Manager na ESP.
pub const WINDOWS_LOADER: &str = "\\EFI\\Microsoft\\Boot\\bootmgfw.efi";
/// Caminho de fallback (removível) que a WPSETUP usa para dar boot no WinPE.
pub const FALLBACK_LOADER: &str = "\\EFI\\BOOT\\BOOTX64.EFI";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BootEntry {
    pub number: u16,
    pub active: bool,
    pub label: String,
    /// Caminho do dispositivo, como o `efibootmgr` mostra depois do label.
    pub device_path: String,
}

impl BootEntry {
    /// A entrada aponta para `loader` na partição com esse PARTUUID?
    /// Compara sem diferenciar maiúsculas, como o firmware e o FAT.
    pub fn points_to(&self, partuuid: &str, loader: &str) -> bool {
        let path = self.device_path.to_ascii_lowercase();
        path.contains(&format!(",gpt,{},", partuuid.to_ascii_lowercase()))
            && path.contains(&loader.to_ascii_lowercase())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct BootState {
    pub current: Option<u16>,
    pub next: Option<u16>,
    pub order: Vec<u16>,
    pub entries: Vec<BootEntry>,
}

impl BootState {
    pub fn entry(&self, number: u16) -> Option<&BootEntry> {
        self.entries.iter().find(|e| e.number == number)
    }
}

fn hex(s: &str) -> Option<u16> {
    u16::from_str_radix(s.trim(), 16).ok()
}

pub fn parse(out: &str) -> BootState {
    let mut state = BootState::default();
    for line in out.lines() {
        if let Some(v) = line.strip_prefix("BootCurrent:") {
            state.current = hex(v);
        } else if let Some(v) = line.strip_prefix("BootNext:") {
            state.next = hex(v);
        } else if let Some(v) = line.strip_prefix("BootOrder:") {
            state.order = v.split(',').filter_map(hex).collect();
        } else if let Some(rest) = line.strip_prefix("Boot")
            && rest.len() > 4
            && rest.is_char_boundary(4)
            && let Some(number) = hex(&rest[..4])
        {
            let rest = &rest[4..];
            let active = rest.starts_with('*');
            let rest = rest.trim_start_matches('*').trim_start();
            let (label, device_path) = rest.split_once('\t').unwrap_or((rest, ""));
            state.entries.push(BootEntry {
                number,
                active,
                label: label.trim_end().to_string(),
                device_path: device_path.trim().to_string(),
            });
        }
    }
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_state() {
        let out = "BootCurrent: 0003\nTimeout: 1 seconds\nBootOrder: 0003,0002,0004\n\
            Boot0002* UEFI:  USB DISK 2.0 PMAP, Partition 2\tPciRoot(0x0)/USB(4,0)\n\
            Boot0003* Limine\tHD(1,GPT,1f5c0cb1-b613-48be-b06f-c8fcf1a4846e,0x1000,0x800000)/\\EFI\\LIMINE\\LIMINE_X64.EFI\n\
            Boot0004  Desativada\tHD(2)\n";
        let state = parse(out);
        assert_eq!(state.current, Some(3));
        assert_eq!(state.order, [3, 2, 4]);
        assert_eq!(state.entry(3).unwrap().label, "Limine");
        assert_eq!(
            state.entry(2).unwrap().label,
            "UEFI:  USB DISK 2.0 PMAP, Partition 2"
        );
        assert!(!state.entry(4).unwrap().active);
        assert!(state.entry(3).unwrap().points_to(
            "1F5C0CB1-B613-48BE-B06F-C8FCF1A4846E",
            "\\efi\\limine\\limine_x64.efi"
        ));
        assert!(
            !state
                .entry(3)
                .unwrap()
                .points_to("1f5c0cb1-b613-48be-b06f-c8fcf1a4846e", "\\EFI\\Microsoft")
        );
    }
}
