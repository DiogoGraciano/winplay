//! Espaço livre num disco GPT, alinhado a 1 MiB.

use crate::size::MIB;
use serde::{Deserialize, Serialize};

pub const ALIGN: u64 = MIB;

/// Trecho do disco em bytes, com `end` exclusivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Extent {
    pub start: u64,
    pub end: u64,
}

impl Extent {
    pub const fn len(self) -> u64 {
        self.end.saturating_sub(self.start)
    }

    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Primeiro e último setor (inclusivo), no tamanho de setor lógico do disco.
    pub const fn sectors(self, lss: u64) -> (u64, u64) {
        (self.start / lss, self.end / lss - 1)
    }
}

pub const fn align_up(v: u64, a: u64) -> u64 {
    v.div_ceil(a) * a
}

pub const fn align_down(v: u64, a: u64) -> u64 {
    v / a * a
}

/// Área utilizável de um disco GPT padrão (128 entradas de 128 bytes), alinhada.
pub fn usable(disk_size: u64, lss: u64) -> Extent {
    let entry_sectors = 16384u64.div_ceil(lss);
    let first = (2 + entry_sectors) * lss;
    let last_exclusive = disk_size.saturating_sub((1 + entry_sectors) * lss);
    Extent {
        start: align_up(first, ALIGN),
        end: align_down(last_exclusive, ALIGN),
    }
}

/// Trechos livres de pelo menos 1 MiB, em ordem no disco.
pub fn free_extents(disk_size: u64, lss: u64, used: &[Extent]) -> Vec<Extent> {
    let area = usable(disk_size, lss);
    let mut used: Vec<Extent> = used.to_vec();
    used.sort_by_key(|e| e.start);
    let mut free = Vec::new();
    let mut cursor = area.start;
    for u in used {
        let gap_end = align_down(u.start, ALIGN).min(area.end);
        if gap_end > cursor {
            free.push(Extent {
                start: cursor,
                end: gap_end,
            });
        }
        cursor = cursor.max(align_up(u.end, ALIGN));
    }
    if area.end > cursor {
        free.push(Extent {
            start: cursor,
            end: area.end,
        });
    }
    free.retain(|e| e.len() >= ALIGN);
    free
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::size::GIB;

    #[test]
    fn usable_area_leaves_room_for_both_headers() {
        let area = usable(100 * GIB, 512);
        assert_eq!(area.start, MIB);
        assert!(area.end <= 100 * GIB - 33 * 512);
        assert_eq!(area.end % MIB, 0);
        let area_4k = usable(100 * GIB, 4096);
        assert_eq!(area_4k.start, MIB);
    }

    #[test]
    fn finds_gaps() {
        let used = [
            Extent {
                start: MIB,
                end: 101 * MIB,
            },
            Extent {
                start: 201 * MIB,
                end: 301 * MIB,
            },
        ];
        let free = free_extents(GIB, 512, &used);
        assert_eq!(
            free[0],
            Extent {
                start: 101 * MIB,
                end: 201 * MIB
            }
        );
        assert_eq!(free[1].start, 301 * MIB);
        assert_eq!(free.len(), 2);
    }

    #[test]
    fn misaligned_partitions_shrink_the_gap() {
        let used = [Extent {
            start: MIB,
            end: 10 * MIB + 7,
        }];
        let free = free_extents(GIB, 512, &used);
        assert_eq!(free[0].start, 11 * MIB);
    }

    #[test]
    fn sectors_are_inclusive() {
        let e = Extent {
            start: MIB,
            end: 2 * MIB,
        };
        assert_eq!(e.sectors(512), (2048, 4095));
        assert_eq!(e.sectors(4096), (256, 511));
    }
}
