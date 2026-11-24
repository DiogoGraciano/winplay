//! Fase 3 com uma ISO de verdade, sem tocar em disco: a "WPSETUP" é uma pasta.
//!
//! Roda só sob demanda, porque precisa da ISO e de ~20 GB livres:
//!
//! ```sh
//! WINPLAY_TEST_ISO=~/Downloads/Win11.iso WINPLAY_TEST_DIR=~/.cache/winplay-test \
//!     cargo test -p winplay-core --test real_iso -- --ignored --nocapture
//! ```

use std::fs;
use std::path::PathBuf;

use winplay_core::Env;
use winplay_core::exec::{Cmd, Executor, RealHost, SystemExecutor};
use winplay_core::stage::iso::{IsoInspector, SevenZipIso};
use winplay_core::stage::prepare::{self, PrepareInput};

#[test]
#[ignore = "precisa de WINPLAY_TEST_ISO e ~20 GB livres"]
fn prepares_a_setup_tree_from_a_real_iso() {
    let iso = PathBuf::from(std::env::var("WINPLAY_TEST_ISO").expect("defina WINPLAY_TEST_ISO"));
    let base = PathBuf::from(std::env::var("WINPLAY_TEST_DIR").expect("defina WINPLAY_TEST_DIR"));
    let _ = fs::remove_dir_all(&base);
    let setup = base.join("wpsetup");
    let work = base.join("work");
    let payload = base.join("payload");
    fs::create_dir_all(payload.join("winplay")).unwrap();
    fs::create_dir_all(&setup).unwrap();
    fs::write(
        payload.join("startnet.cmd"),
        "wpeinit\r\ncall X:\\winplay\\deploy.cmd\r\n",
    )
    .unwrap();
    fs::write(
        payload.join("winplay/install_id.txt"),
        "00000000-0000-0000-0000-000000000001\r\n",
    )
    .unwrap();

    let env = Env {
        exec: &SystemExecutor,
        host: &RealHost,
    };
    let info = SevenZipIso { env }.inspect(&iso).unwrap();
    let pro = info
        .images
        .iter()
        .find(|i| i.name == "Windows 11 Pro")
        .expect("Windows 11 Pro na ISO");
    println!("imagem: {} (índice {})", pro.name, pro.index);

    let input = PrepareInput {
        iso: &iso,
        install_path: &info.install_path,
        kind: info.kind,
        index: pro.index,
        setup_root: &setup,
        work_dir: &work,
        payload_dir: &payload,
    };
    let sums = prepare::prepare(&SystemExecutor, &input, &|m| println!("- {m}")).unwrap();
    println!("{sums:#?}");
    assert!(!work.exists(), "o diretório de trabalho precisa sumir");
    assert!(setup.join("efi/boot/bootx64.efi").exists());
    assert!(setup.join("efi/microsoft/boot/bcd").exists());
    assert!(setup.join("boot/boot.sdi").exists());
    for f in fs::read_dir(setup.join("sources")).unwrap().flatten() {
        let len = f.metadata().unwrap().len();
        assert!(
            len < 4 * 1024 * 1024 * 1024,
            "{:?} passa do limite do FAT32",
            f.file_name()
        );
    }
    assert!(prepare::verify(&setup, &sums).unwrap().is_empty());

    // O índice 1 do boot.wim é o bootável e tem o payload.
    let boot_wim = setup.join("sources/boot.wim");
    let info = SystemExecutor
        .run_ok(&Cmd::probe("wimlib-imagex", ["info"]).arg(boot_wim.to_string_lossy()))
        .unwrap();
    assert!(
        info.lines()
            .any(|l| l.starts_with("Boot Index:") && l.trim_end().ends_with('1')),
        "{info}"
    );
    let dir = SystemExecutor
        .run_ok(
            &Cmd::probe("wimlib-imagex", ["dir"])
                .arg(boot_wim.to_string_lossy())
                .arg("1")
                .arg("--path=/winplay"),
        )
        .unwrap();
    assert!(dir.contains("install_id.txt"), "{dir}");
    let startnet = SystemExecutor
        .run_ok(
            &Cmd::probe("wimlib-imagex", ["extract"])
                .arg(boot_wim.to_string_lossy())
                .arg("1")
                .arg("/Windows/System32/startnet.cmd")
                .arg("--to-stdout"),
        )
        .unwrap();
    assert!(startnet.contains("deploy.cmd"), "{startnet}");
    let total: u64 = fs::read_dir(setup.join("sources"))
        .unwrap()
        .flatten()
        .map(|f| f.metadata().unwrap().len())
        .sum();
    println!(
        "WPSETUP/sources: {:.2} GiB",
        total as f64 / (1u64 << 30) as f64
    );
}
