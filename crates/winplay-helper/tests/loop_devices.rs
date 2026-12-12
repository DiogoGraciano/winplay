//! Teste de integração com discos de loop (spec, seção 13). Precisa de root.
//!
//! Cria um disco esparso que imita um disco com Linux (uma partição ext4 com
//! dados), roda o plano de verdade do core e o helper de verdade (como biblioteca,
//! com registro e montagens em diretórios temporários) e confere que nada fora das
//! partições do winplay mudou.
//!
//! ```sh
//! cargo test -p winplay-helper --test loop_devices --no-run   # como usuário
//! sudo target/debug/deps/loop_devices-<hash> --ignored --nocapture
//! ```

#![allow(clippy::unwrap_used)] // arquivo só de teste

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};
use winplay_core::Env;
use winplay_core::config::Config;
use winplay_core::exec::RealHost;
use winplay_core::plan::{self, Confirmation, PlanOptions, RandomIds};
use winplay_core::stage::iso::{ImageKind, IsoError, IsoInfo, IsoInspector, WimImage};
use winplay_helper::{Ctx, Flavor, handle};
use winplay_proto::exec::SystemExecutor;
use winplay_proto::helper::{Request, Response};
use winplay_proto::{ByteSize, Role};

const DISK_GIB: u64 = 100;

fn sh(cmd: &str, args: &[&str]) -> String {
    let out = Command::new(cmd)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("{cmd}: {e}"));
    assert!(
        out.status.success(),
        "{cmd} {args:?} falhou: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// SHA-256 de um trecho do arquivo do disco (para conferir que não mudou).
fn hash_region(file: &Path, start: u64, len: u64) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = fs::File::open(file).unwrap();
    f.seek(SeekFrom::Start(start)).unwrap();
    let mut h = Sha256::new();
    let mut left = len;
    let mut buf = vec![0u8; 1 << 20];
    while left > 0 {
        let n = f.read(&mut buf[..left.min(1 << 20) as usize]).unwrap();
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        left -= n as u64;
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

struct Loop {
    dev: String,
}

impl Drop for Loop {
    fn drop(&mut self) {
        let _ = Command::new("losetup").args(["-d", &self.dev]).status();
    }
}

struct FakeIso;

impl IsoInspector for FakeIso {
    fn inspect(&self, _: &Path) -> Result<IsoInfo, IsoError> {
        Ok(IsoInfo {
            install_path: "sources/install.wim".into(),
            kind: ImageKind::Wim,
            install_size: ByteSize::gib(5),
            boot_files_size: ByteSize::mib(600),
            images: vec![WimImage {
                index: 1,
                name: "Windows 11 Pro".into(),
                architecture: Some("x86_64".into()),
                languages: vec!["pt-BR".into()],
                default_language: None,
                total_bytes: None,
            }],
        })
    }
}

fn call(ctx: &Ctx<'_>, req: Request) -> Result<serde_json::Value, String> {
    match handle(ctx, Flavor::Admin, req.op(), &req) {
        Response::Ok { data } => Ok(data),
        Response::Erro { message } => Err(message),
    }
}

/// Link `/dev/disk/by-loop-inode/...` do loop (o winplay exige caminho estável).
fn stable_link(dev: &str) -> String {
    sh("udevadm", &["settle"]);
    let dir = Path::new("/dev/disk/by-loop-inode");
    for entry in fs::read_dir(dir).expect("sem /dev/disk/by-loop-inode (systemd-udev >= 252)") {
        let path = entry.unwrap().path();
        if fs::canonicalize(&path).ok().as_deref() == Some(Path::new(dev)) {
            return path.to_string_lossy().into_owned();
        }
    }
    panic!("nenhum link by-loop-inode para {dev}");
}

#[test]
#[ignore = "precisa de root: cria discos de loop e particiona"]
fn partition_and_uninstall_on_a_loop_device_touch_nothing_else() {
    if !rustix::process::geteuid().is_root() {
        eprintln!("pulando: rode como root");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let image = tmp.path().join("disk.img");
    fs::File::create(&image)
        .unwrap()
        .set_len(DISK_GIB << 30)
        .unwrap();

    // Um "Linux" ocupando o primeiro GiB, com dados.
    sh(
        "sgdisk",
        &[
            "--new=1:2048:+1G",
            "--typecode=1:8300",
            image.to_str().unwrap(),
        ],
    );
    let dev = sh(
        "losetup",
        &["--find", "--show", "--partscan", image.to_str().unwrap()],
    )
    .trim()
    .to_string();
    let _loop = Loop { dev: dev.clone() };
    sh("udevadm", &["settle"]);
    let linux = format!("{dev}p1");
    sh("mkfs.ext4", &["-q", "-F", "-L", "linux", &linux]);
    let mnt = tmp.path().join("linux");
    fs::create_dir(&mnt).unwrap();
    sh("mount", &[&linux, mnt.to_str().unwrap()]);
    fs::write(mnt.join("dados.txt"), "nao pode mudar").unwrap();
    sh("umount", &[mnt.to_str().unwrap()]);
    let linux_region = (1u64 << 20, 1u64 << 30);
    let before = hash_region(&image, linux_region.0, linux_region.1);

    // Plano de verdade do core, com o disco de loop.
    let by_loop = stable_link(&dev);
    let yaml = format!(
        "alvo:\n  disco: {by_loop}\n  modo: espaco-livre\n  tamanho: 64G\n  esp: nova\n\
         windows:\n  iso: /w.iso\n  edicao: Windows 11 Pro\n  usuario: jogador\n\
         biblioteca:\n  particao: criar\n  tamanho: 4G\n"
    );
    let config = Config::parse(&yaml).unwrap();
    let env = Env {
        exec: &SystemExecutor,
        host: &RealHost,
    };
    let options = PlanOptions {
        allow_removable: true,
        ..Default::default()
    };
    let plan = plan::build(env, &FakeIso, &config, options, &mut RandomIds);
    let hardware_or_loop = |code: &str| code.starts_with("hw.") || code == "config.disco_loop";
    assert!(
        plan.issues
            .iter()
            .all(|i| hardware_or_loop(i.code) || i.severity != winplay_core::Severity::Error),
        "{:#?}",
        plan.issues
    );
    let layout = plan.layout.clone().expect("layout");
    let size = plan.format_target().unwrap().1.to_string();
    // Problemas de hardware da máquina de teste não importam aqui.
    let mut plan = plan;
    plan.issues.retain(|i| !hardware_or_loop(i.code));
    let confirmed = plan::confirm(
        plan,
        Confirmation {
            label: "GAMEWIN",
            size: &size,
            accept_data_loss: false,
        },
    )
    .unwrap();
    let mut req = confirmed.partition_request().unwrap();

    let resolve = |p: &Path| fs::canonicalize(p);
    let ctx = Ctx {
        exec: &SystemExecutor,
        registry_dir: tmp.path().join("lib"),
        mount_base: tmp.path().join("run"),
        polkit_rules_dir: tmp.path().join("polkit"),
        caller_uid: 0,
        caller_gid: 0,
        resolve: &resolve,
        sleep: &|ms| std::thread::sleep(std::time::Duration::from_millis(ms)),
        allow_loop_devices: true,
    };

    // A tabela mudou entre o plano e a execução: recusado sem escrever nada.
    let mut changed = req.clone();
    changed.disk.ptuuid = Some("00000000-0000-0000-0000-000000000000".into());
    let msg = call(&ctx, Request::Partition(Box::new(changed))).unwrap_err();
    assert!(msg.contains("mudou desde o plano"), "{msg}");
    assert_eq!(hash_region(&image, linux_region.0, linux_region.1), before);

    // Particiona de verdade.
    call(&ctx, Request::Partition(Box::new(req.clone()))).unwrap();
    sh("udevadm", &["settle"]);
    for p in layout.new_partitions.iter().filter(|p| p.role.has_marker()) {
        let path = PathBuf::from(format!("/dev/disk/by-partuuid/{}", p.partuuid));
        assert!(path.exists(), "{} não apareceu", p.role.label());
    }
    let mounted: winplay_proto::helper::MountResult = serde_json::from_value(
        call(
            &ctx,
            Request::Mount {
                install_id: req.install_id,
                role: Role::Setup,
                read_only: true,
            },
        )
        .unwrap(),
    )
    .unwrap();
    let marker = fs::read_to_string(Path::new(&mounted.path).join("winplay.marker")).unwrap();
    assert!(marker.contains(&req.install_id.to_string()));
    call(
        &ctx,
        Request::Umount {
            install_id: req.install_id,
            role: Role::Setup,
        },
    )
    .unwrap();
    assert_eq!(
        hash_region(&image, linux_region.0, linux_region.1),
        before,
        "o Linux mudou"
    );

    // Marcador forjado sem registro: outra instalação não consegue nada.
    req.install_id = uuid::Uuid::new_v4();
    let msg = call(
        &ctx,
        Request::Mount {
            install_id: req.install_id,
            role: Role::Setup,
            read_only: true,
        },
    )
    .unwrap_err();
    assert!(msg.contains("não há registro"), "{msg}");

    // Uninstall: apaga só o que o winplay criou.
    let id = confirmed.plan().install_id;
    for role in [Role::Setup, Role::Games, Role::Target, Role::Msr, Role::Esp] {
        call(
            &ctx,
            Request::DeletePartition {
                install_id: id,
                role,
            },
        )
        .unwrap();
    }
    call(&ctx, Request::Forget { install_id: id }).unwrap();
    let table = sh("sgdisk", &["--print", &dev]);
    let parts = table
        .lines()
        .filter(|l| l.trim_start().starts_with(|c: char| c.is_ascii_digit()))
        .count();
    assert_eq!(parts, 1, "só a partição do Linux sobra:\n{table}");
    assert_eq!(
        hash_region(&image, linux_region.0, linux_region.1),
        before,
        "o Linux mudou"
    );
}
