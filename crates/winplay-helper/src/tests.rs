//! Testes do helper com um sistema simulado: `lsblk` com estado, NVRAM UEFI falsa e
//! montagens que guardam os arquivos de cada partição.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Value, json};
use uuid::Uuid;
use winplay_core::Env;
use winplay_core::config::Config;
use winplay_core::exec::fake::FakeHost;
use winplay_core::plan::{self, Confirmation, PlanOptions, SequentialIds};
use winplay_core::stage::iso::{ImageKind, IsoError, IsoInfo, IsoInspector, WimImage};
use winplay_proto::exec::{Cmd, Effect, ExecError, Executor, Output};
use winplay_proto::helper::{BootTarget, EntryResult, PartitionRequest, Request, Response};
use winplay_proto::{ByteSize, Role};

use crate::{Ctx, Flavor, handle};

const SECOND_DISK: &str = "/dev/disk/by-id/nvme-WD_BLACK_SN850X_2000GB_WD000002";
const LINUX_DISK: &str = "/dev/disk/by-id/nvme-Samsung_SSD_980_1TB_S64ANS0T000001";

fn fixture() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/lsblk/workstation.json"
    );
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// Disco, número, PARTUUID, fstype e tipo GPT de uma partição a criar.
type Pending = (String, u64, Uuid, &'static str, &'static str);

/// Sistema simulado.
struct FakeSystem {
    lsblk: Mutex<Value>,
    efi: Mutex<Efi>,
    /// Arquivos de cada partição, por caminho do dispositivo (`/dev/nvme1n1p2`).
    files: Mutex<HashMap<String, BTreeMap<String, Vec<u8>>>>,
    mounts: Mutex<HashMap<String, String>>,
    log: Mutex<Vec<Cmd>>,
    /// Partições que "aparecem" no lsblk quando o sgdisk roda.
    pending: Mutex<Vec<Pending>>,
    /// Saída simulada do `wipefs -n` por dispositivo.
    wipefs: Mutex<HashMap<String, String>>,
}

#[derive(Clone)]
struct Efi {
    current: u16,
    next: Option<u16>,
    order: Vec<u16>,
    entries: BTreeMap<u16, (String, String)>,
}

impl Efi {
    fn render(&self) -> String {
        let mut s = format!("BootCurrent: {:04X}\n", self.current);
        if let Some(n) = self.next {
            s += &format!("BootNext: {n:04X}\n");
        }
        let order: Vec<String> = self.order.iter().map(|n| format!("{n:04X}")).collect();
        s += &format!("BootOrder: {}\n", order.join(","));
        for (n, (label, path)) in &self.entries {
            s += &format!("Boot{n:04X}* {label}\t{path}\n");
        }
        s
    }
}

impl FakeSystem {
    fn new() -> Self {
        let mut entries = BTreeMap::new();
        entries.insert(1, ("Linux Boot Manager".into(), "HD(1,GPT,11111111-0000-4000-8000-000000000001,0x800,0x200000)/\\EFI\\systemd\\systemd-bootx64.efi".into()));
        entries.insert(0, ("UEFI: PXE".into(), "PciRoot(0x0)".into()));
        Self {
            lsblk: Mutex::new(fixture()),
            efi: Mutex::new(Efi {
                current: 1,
                next: None,
                order: vec![1, 0],
                entries,
            }),
            files: Mutex::new(HashMap::new()),
            mounts: Mutex::new(HashMap::new()),
            log: Mutex::new(Vec::new()),
            pending: Mutex::new(Vec::new()),
            wipefs: Mutex::new(HashMap::new()),
        }
    }

    fn mutations(&self) -> Vec<Cmd> {
        self.log
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c.effect == Effect::Mutate)
            .cloned()
            .collect()
    }

    fn disk_commands(&self) -> Vec<String> {
        self.mutations()
            .into_iter()
            .filter(|c| !matches!(c.program.as_str(), "mount" | "umount"))
            .map(|c| c.to_string())
            .collect()
    }

    /// Acrescenta uma partição ao disco no `lsblk`.
    fn add_partition(&self, disk: &str, n: u64, partuuid: Uuid, fstype: &str, parttype: &str) {
        let mut l = self.lsblk.lock().unwrap();
        let disk = l["blockdevices"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|d| d["path"] == disk)
            .unwrap();
        let path = format!("{}p{n}", disk["path"].as_str().unwrap());
        disk["children"].as_array_mut().unwrap().push(json!({
            "name": path.trim_start_matches("/dev/"), "path": path, "type": "part", "size": 1073741824u64,
            "start": 2048 * n * 1000, "partn": n, "partuuid": partuuid.to_string(), "fstype": fstype,
            "parttype": parttype, "mountpoints": [null]
        }));
    }

    fn set_mountpoint(&self, partuuid: &str, mp: Option<&str>) {
        let mut l = self.lsblk.lock().unwrap();
        for disk in l["blockdevices"].as_array_mut().unwrap() {
            for p in disk["children"].as_array_mut().unwrap() {
                if p["partuuid"] == partuuid {
                    p["mountpoints"] = json!([mp]);
                }
            }
        }
    }

    /// O `lsblk` mostra a montagem, como o de verdade.
    fn set_device_mount(&self, device: &str, mp: Option<&str>) {
        let mut l = self.lsblk.lock().unwrap();
        for disk in l["blockdevices"].as_array_mut().unwrap() {
            for p in disk["children"].as_array_mut().into_iter().flatten() {
                if p["path"] == device {
                    p["mountpoints"] = json!([mp]);
                }
            }
        }
    }

    /// `/dev/disk/by-partuuid/X` → caminho do dispositivo, como o udev faria.
    fn device_of(&self, dev: &str) -> String {
        let Some(uuid) = dev.strip_prefix("/dev/disk/by-partuuid/") else {
            return dev.to_string();
        };
        let l = self.lsblk.lock().unwrap();
        for disk in l["blockdevices"].as_array().unwrap() {
            for p in disk["children"].as_array().unwrap_or(&vec![]) {
                if p["partuuid"] == uuid {
                    return p["path"].as_str().unwrap().to_string();
                }
            }
        }
        dev.to_string()
    }

    fn put_file(&self, device: &str, rel: &str, content: &[u8]) {
        self.files
            .lock()
            .unwrap()
            .entry(device.into())
            .or_default()
            .insert(rel.into(), content.to_vec());
    }

    fn file(&self, device: &str, rel: &str) -> Option<Vec<u8>> {
        self.files
            .lock()
            .unwrap()
            .get(device)
            .and_then(|f| f.get(rel).cloned())
    }
}

fn walk(root: &Path, base: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
    for e in fs::read_dir(root).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, base, out);
        } else {
            let rel = p.strip_prefix(base).unwrap().to_string_lossy().into_owned();
            out.insert(rel, fs::read(&p).unwrap());
        }
    }
}

impl Executor for FakeSystem {
    fn run(&self, cmd: &Cmd) -> Result<Output, ExecError> {
        self.log.lock().unwrap().push(cmd.clone());
        let args: Vec<&str> = cmd.args.iter().map(String::as_str).collect();
        match cmd.program.as_str() {
            "lsblk" => Ok(Output::ok(self.lsblk.lock().unwrap().to_string())),
            "efibootmgr" => {
                let mut efi = self.efi.lock().unwrap();
                match args.first().copied() {
                    Some("--create-only") => {
                        let n = (0..).find(|n| !efi.entries.contains_key(n)).unwrap();
                        let part = args[args.iter().position(|a| *a == "--part").unwrap() + 1];
                        efi.entries.insert(
                            n,
                            (
                                "winplay setup".into(),
                                format!("HD({part},GPT,x)/\\EFI\\BOOT\\BOOTX64.EFI"),
                            ),
                        );
                    }
                    Some("--bootnext") => {
                        efi.next = Some(u16::from_str_radix(args[1], 16).unwrap())
                    }
                    Some("--bootorder") => {
                        efi.order = args[1]
                            .split(',')
                            .map(|n| u16::from_str_radix(n, 16).unwrap())
                            .collect()
                    }
                    Some("--delete-bootnum") => {
                        let n = u16::from_str_radix(args[2], 16).unwrap();
                        efi.entries.remove(&n);
                        efi.order.retain(|x| *x != n);
                    }
                    _ => {}
                }
                Ok(Output::ok(efi.render()))
            }
            "mount" => {
                let (dev, target) = (args[args.len() - 2], args[args.len() - 1]);
                let device = self.device_of(dev);
                let files = self
                    .files
                    .lock()
                    .unwrap()
                    .get(&device)
                    .cloned()
                    .unwrap_or_default();
                for (rel, content) in files {
                    let p = Path::new(target).join(rel);
                    fs::create_dir_all(p.parent().unwrap()).unwrap();
                    fs::write(p, content).unwrap();
                }
                self.set_device_mount(&device, Some(target));
                self.mounts.lock().unwrap().insert(target.into(), device);
                Ok(Output::ok(""))
            }
            "umount" => {
                let target = args[0];
                let device = self.mounts.lock().unwrap().remove(target);
                if let Some(device) = device {
                    self.set_device_mount(&device, None);
                    let mut files = BTreeMap::new();
                    walk(Path::new(target), Path::new(target), &mut files);
                    self.files.lock().unwrap().insert(device, files);
                    let _ = fs::remove_dir_all(target);
                }
                Ok(Output::ok(""))
            }
            "sgdisk" => {
                let pending: Vec<_> = self.pending.lock().unwrap().drain(..).collect();
                for (disk, n, uuid, fs, ty) in pending {
                    self.add_partition(&disk, n, uuid, fs, ty);
                }
                Ok(Output::ok(""))
            }
            "wipefs" => {
                let dev = args.last().copied().unwrap_or("");
                let out = self
                    .wipefs
                    .lock()
                    .unwrap()
                    .get(dev)
                    .cloned()
                    .unwrap_or_default();
                Ok(Output::ok(out))
            }
            _ => Ok(Output::ok("")),
        }
    }
}

struct Harness {
    sys: FakeSystem,
    dir: tempfile::TempDir,
}

impl Harness {
    fn new() -> Self {
        Self {
            sys: FakeSystem::new(),
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn call(&self, flavor: Flavor, req: &Request) -> Response {
        let resolve = |p: &Path| -> std::io::Result<PathBuf> {
            let s = p.to_string_lossy();
            Ok(PathBuf::from(match s.as_ref() {
                SECOND_DISK => "/dev/nvme1n1".to_string(),
                LINUX_DISK => "/dev/nvme0n1".to_string(),
                other if other.starts_with("/dev/disk/by-partuuid/") => self.sys.device_of(other),
                other => return Err(std::io::Error::other(format!("{other} não existe"))),
            }))
        };
        let ctx = Ctx {
            exec: &self.sys,
            registry_dir: self.dir.path().join("lib"),
            mount_base: self.dir.path().join("run"),
            polkit_rules_dir: self.dir.path().join("polkit"),
            caller_uid: 1000,
            caller_gid: 1000,
            resolve: &resolve,
            sleep: &|_| {},
            allow_loop_devices: false,
        };
        handle(&ctx, flavor, req.op(), req)
    }

    fn ok<T: serde::de::DeserializeOwned>(&self, req: &Request) -> T {
        match self.call(Flavor::Admin, req) {
            Response::Ok { data } => serde_json::from_value(data).unwrap(),
            Response::Erro { message } => panic!("{} recusado: {message}", req.op()),
        }
    }

    fn refused(&self, flavor: Flavor, req: &Request) -> String {
        match self.call(flavor, req) {
            Response::Erro { message } => message,
            Response::Ok { .. } => panic!("{} deveria ter sido recusado", req.op()),
        }
    }

    fn registry(&self, id: Uuid) -> Value {
        serde_json::from_str(
            &fs::read_to_string(self.dir.path().join("lib").join(format!("{id}.json"))).unwrap(),
        )
        .unwrap()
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

/// Plano de verdade do core, confirmado, a partir da mesma fixture.
fn planned(disk: &str, esp: &str) -> (PartitionRequest, Vec<String>) {
    let yaml = format!(
        "alvo:\n  disco: {disk}\n  modo: espaco-livre\n  tamanho: 100G\n  esp: {esp}\nwindows:\n  iso: /w.iso\n  edicao: Windows 11 Pro\n  usuario: jogador\n"
    );
    let config = Config::parse(&yaml).unwrap();
    let host = FakeHost::new()
        .link(SECOND_DISK, "/dev/nvme1n1")
        .link(LINUX_DISK, "/dev/nvme0n1")
        .file("/sys/firmware/efi/x", "")
        .file("/sys/class/tpm/tpm0/tpm_version_major", "2")
        .file(
            "/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c",
            vec![6, 0, 0, 0, 1],
        )
        .file(
            "/proc/cpuinfo",
            "model name: AMD Ryzen 7 5700X3D\nflags: sse4_2 popcnt\n",
        );
    let sys = FakeSystem::new();
    let plan = plan::build(
        Env {
            exec: &sys,
            host: &host,
        },
        &FakeIso,
        &config,
        PlanOptions::default(),
        &mut SequentialIds(0x100),
    );
    assert!(plan.is_executable(), "{:#?}", plan.issues);
    let commands = plan.commands.iter().map(ToString::to_string).collect();
    let (label, size) = plan.format_target().unwrap();
    let size = size.to_string();
    let confirmed = plan::confirm(
        plan,
        Confirmation {
            label,
            size: &size,
            accept_data_loss: false,
        },
    )
    .unwrap();
    (confirmed.partition_request().unwrap(), commands)
}

/// As partições do pedido aparecem no `lsblk` quando o sgdisk rodar.
fn materialize(h: &Harness, req: &PartitionRequest) {
    for p in &req.layout.new_partitions {
        let (fs, ty) = match p.role {
            Role::Esp => ("vfat", "c12a7328-f81f-11d2-ba4b-00a0c93ec93b"),
            Role::Msr => ("", "e3c9e316-0b5c-4db8-817d-f92df00215ae"),
            Role::Setup => ("vfat", "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7"),
            _ => ("ntfs", "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7"),
        };
        let disk = if req.disk.by_id == SECOND_DISK {
            "/dev/nvme1n1"
        } else {
            "/dev/nvme0n1"
        };
        h.sys
            .pending
            .lock()
            .unwrap()
            .push((disk.into(), p.number, p.partuuid, fs, ty));
    }
}

fn unwrap_ok(r: Response) -> Value {
    match r {
        Response::Ok { data } => data,
        Response::Erro { message } => panic!("recusado: {message}"),
    }
}

/// Particiona o disco de teste e devolve o pedido usado.
fn partitioned(h: &Harness, disk: &str, esp: &str) -> PartitionRequest {
    let (req, _) = planned(disk, esp);
    materialize(h, &req);
    unwrap_ok(h.call(Flavor::Admin, &Request::Partition(Box::new(req.clone()))));
    req
}

#[test]
fn partition_runs_exactly_the_planned_commands_and_writes_markers() {
    let h = Harness::new();
    let (req, planned_commands) = planned(SECOND_DISK, "nova");
    materialize(&h, &req);
    unwrap_ok(h.call(Flavor::Admin, &Request::Partition(Box::new(req.clone()))));

    // Os comandos de disco são exatamente os que o `plan` mostrou.
    assert_eq!(h.sys.disk_commands(), planned_commands);

    // Um marcador por partição com sistema de arquivos, com o PARTUUID certo.
    for p in req
        .layout
        .new_partitions
        .iter()
        .filter(|p| p.role.has_marker())
    {
        let device = h
            .sys
            .device_of(&format!("/dev/disk/by-partuuid/{}", p.partuuid));
        let marker = h
            .sys
            .file(&device, "winplay.marker")
            .unwrap_or_else(|| panic!("sem marcador em {:?}", p.role));
        let marker: Value = serde_json::from_slice(&marker).unwrap();
        assert_eq!(marker["install_id"], req.install_id.to_string());
        assert_eq!(marker["partuuid"], p.partuuid.to_string());
        assert_eq!(marker["criado_por_winplay"], true);
    }
    let reg = h.registry(req.install_id);
    assert_eq!(
        reg["partitions"].as_array().unwrap().len(),
        4,
        "ESP, MSR, GAMEWIN, WPSETUP"
    );
    assert_eq!(reg["disk"]["serial"], "WD000002");
}

#[test]
fn partition_refuses_when_the_table_changed_since_the_plan() {
    let h = Harness::new();
    let (req, _) = planned(SECOND_DISK, "nova");
    // Alguém apagou a partição de backup depois do plano.
    h.sys.lsblk.lock().unwrap()["blockdevices"][1]["children"] = json!([]);
    let msg = h.refused(Flavor::Admin, &Request::Partition(Box::new(req.clone())));
    assert!(msg.contains("mudou desde o plano"), "{msg}");
    assert!(h.sys.mutations().is_empty(), "nada pode ter sido escrito");
    assert!(
        !h.dir
            .path()
            .join("lib")
            .join(format!("{}.json", req.install_id))
            .exists()
    );
}

#[test]
fn partition_refuses_a_layout_outside_free_space() {
    let h = Harness::new();
    let (mut req, _) = planned(SECOND_DISK, "nova");
    // Um cliente adulterado tenta criar a GAMEWIN em cima da partição de backup.
    let target = req
        .layout
        .new_partitions
        .iter_mut()
        .find(|p| p.role == Role::Target)
        .unwrap();
    target.extent.start = 1024 * 1024;
    target.first_sector = 2048;
    let msg = h.refused(Flavor::Admin, &Request::Partition(Box::new(req)));
    assert!(msg.contains("não cabe no espaço livre"), "{msg}");
    assert!(h.sys.mutations().is_empty());
}

#[test]
fn whole_disk_unmounts_data_partition_when_requested_and_refuses_system_disk() {
    let h = Harness::new();
    // Monta a partição do segundo disco em /mnt/Dados-SSD2 (dados, não sistema).
    {
        let mut l = h.sys.lsblk.lock().unwrap();
        let disk = l["blockdevices"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|d| d["path"] == "/dev/nvme1n1")
            .unwrap();
        disk["children"][0]["mountpoints"] = json!(["/mnt/Dados-SSD2"]);
    }
    h.sys
        .mounts
        .lock()
        .unwrap()
        .insert("/mnt/Dados-SSD2".into(), "/dev/nvme1n1p1".into());

    let yaml = format!(
        "alvo:\n  disco: {SECOND_DISK}\n  modo: disco-inteiro\n  esp: nova\nwindows:\n  iso: /w.iso\n  edicao: Windows 11 Pro\n  usuario: jogador\n"
    );
    let config = Config::parse(&yaml).unwrap();
    let host = FakeHost::new()
        .link(SECOND_DISK, "/dev/nvme1n1")
        .link(LINUX_DISK, "/dev/nvme0n1")
        .file("/sys/firmware/efi/x", "")
        .file("/sys/class/tpm/tpm0/tpm_version_major", "2")
        .file(
            "/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c",
            vec![6, 0, 0, 0, 1],
        )
        .file(
            "/proc/cpuinfo",
            "model name: AMD Ryzen 7 5700X3D\nflags: sse4_2 popcnt\n",
        );

    // Sem unmount_disk: plano recusado.
    let blocked = plan::build(
        Env {
            exec: &h.sys,
            host: &host,
        },
        &FakeIso,
        &config,
        PlanOptions::default(),
        &mut SequentialIds(0x500),
    );
    assert!(!blocked.is_executable());

    // Com unmount_disk: plano aceito (com aviso e exigindo APAGAR), helper desmonta antes do sgdisk.
    let plan = plan::build(
        Env {
            exec: &h.sys,
            host: &host,
        },
        &FakeIso,
        &config,
        PlanOptions {
            unmount_disk: true,
            ..Default::default()
        },
        &mut SequentialIds(0x500),
    );
    assert!(plan.is_executable(), "{:#?}", plan.issues);
    assert!(plan.destroys_data());
    let (label, size) = plan.format_target().unwrap();
    let size = size.to_string();
    let confirmed = plan::confirm(
        plan,
        Confirmation {
            label,
            size: &size,
            accept_data_loss: true,
        },
    )
    .unwrap();
    let req = confirmed.partition_request().unwrap();
    assert!(req.unmount_disk);
    materialize(&h, &req);
    unwrap_ok(h.call(Flavor::Admin, &Request::Partition(Box::new(req))));
    assert!(
        h.sys
            .mutations()
            .iter()
            .any(|c| c.program == "umount" && c.args.iter().any(|a| a == "/mnt/Dados-SSD2")),
        "helper precisa desmontar /mnt/Dados-SSD2 antes do sgdisk"
    );

    // Disco do sistema Linux (/ e /boot): recusado MESMO com unmount_disk = true!
    let linux_yaml = format!(
        "alvo:\n  disco: {LINUX_DISK}\n  modo: disco-inteiro\n  esp: nova\nwindows:\n  iso: /w.iso\n  edicao: Windows 11 Pro\n  usuario: jogador\n"
    );
    let linux_cfg = Config::parse(&linux_yaml).unwrap();
    let linux_plan = plan::build(
        Env {
            exec: &h.sys,
            host: &host,
        },
        &FakeIso,
        &linux_cfg,
        PlanOptions {
            unmount_disk: true,
            ..Default::default()
        },
        &mut SequentialIds(0x600),
    );
    assert!(
        !linux_plan.is_executable(),
        "disco do sistema nunca pode usar disco-inteiro"
    );
}

#[test]
fn partition_twice_is_refused() {
    let h = Harness::new();
    let req = partitioned(&h, SECOND_DISK, "nova");
    let msg = h.refused(Flavor::Admin, &Request::Partition(Box::new(req)));
    assert!(msg.contains("já foi particionada"), "{msg}");
}

#[test]
fn session_helper_only_accepts_passwordless_operations() {
    let h = Harness::new();
    let id = Uuid::from_u128(9);
    let msg = h.refused(Flavor::Session, &Request::EspRestore { install_id: id });
    assert!(msg.contains("não é permitido no helper de sessão"), "{msg}");
    let msg = h.refused(
        Flavor::Session,
        &Request::Bootnext {
            install_id: id,
            target: BootTarget::Setup,
        },
    );
    assert!(msg.contains("não é permitido"), "{msg}");
    let msg = h.refused(
        Flavor::Session,
        &Request::Umount {
            install_id: id,
            role: Role::Esp,
        },
    );
    assert!(msg.contains("não é permitido"), "{msg}");
    let msg = h.refused(
        Flavor::Session,
        &Request::Umount {
            install_id: id,
            role: Role::Setup,
        },
    );
    assert!(msg.contains("não é permitido"), "{msg}");
}

#[test]
fn partition_refuses_loop_device_when_disallowed() {
    let h = Harness::new();
    let (mut req, _) = planned(SECOND_DISK, "nova");
    req.disk.by_id = "/dev/disk/by-loop-inode/1-2".into();
    let msg = h.refused(Flavor::Admin, &Request::Partition(Box::new(req)));
    assert!(msg.contains("/dev/disk/by-id/"), "{msg}");
    assert!(h.sys.mutations().is_empty());
}

#[test]
fn partition_refuses_reused_target_when_wipefs_finds_signatures() {
    let h = Harness::new();
    // Cria uma partição "sem fstype no lsblk" no segundo disco, mas com assinatura no wipefs -n.
    let reused_uuid = Uuid::from_u128(0x9999);
    let mut l = h.sys.lsblk.lock().unwrap();
    let disk = l["blockdevices"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|d| d["path"] == "/dev/nvme1n1")
        .unwrap();
    disk["children"].as_array_mut().unwrap().push(json!({
        "name": "nvme1n1p2",
        "path": "/dev/nvme1n1p2",
        "type": "part",
        "size": 100u64 << 30,
        "start": 1050675200u64,
        "partn": 2u64,
        "partuuid": reused_uuid.to_string(),
        "fstype": null,
        "parttype": "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7",
        "mountpoints": [null]
    }));
    drop(l);
    h.sys.wipefs.lock().unwrap().insert(
        "/dev/nvme1n1p2".into(),
        "0x3  ntfs  [filesystem]  GAMEWIN\n".into(),
    );

    let yaml = format!(
        "alvo:\n  disco: {SECOND_DISK}\n  modo: particao-existente\n  particao: /dev/disk/by-partuuid/{reused_uuid}\n  esp: nova\nwindows:\n  iso: /w.iso\n  edicao: Windows 11 Pro\n  usuario: jogador\n"
    );
    let config = Config::parse(&yaml).unwrap();
    let host = FakeHost::new()
        .link(SECOND_DISK, "/dev/nvme1n1")
        .file("/sys/firmware/efi/x", "")
        .file("/sys/class/tpm/tpm0/tpm_version_major", "2")
        .file(
            "/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c",
            vec![6, 0, 0, 0, 1],
        )
        .file(
            "/proc/cpuinfo",
            "model name: AMD Ryzen 7 5700X3D\nflags: sse4_2 popcnt\n",
        );
    let plan = plan::build(
        Env {
            exec: &h.sys,
            host: &host,
        },
        &FakeIso,
        &config,
        PlanOptions::default(),
        &mut SequentialIds(0x200),
    );
    assert!(plan.is_executable(), "{:#?}", plan.issues);
    let (label, size) = plan.format_target().unwrap();
    let size = size.to_string();
    let confirmed = plan::confirm(
        plan,
        Confirmation {
            label,
            size: &size,
            accept_data_loss: false,
        },
    )
    .unwrap();
    let req = confirmed.partition_request().unwrap();
    let msg = h.refused(Flavor::Admin, &Request::Partition(Box::new(req)));
    assert!(msg.contains("wipefs -n"), "{msg}");
    assert!(h.sys.mutations().is_empty());
}

#[test]
fn delete_partition_recovers_when_partition_is_already_absent_on_registered_disk() {
    let h = Harness::new();
    let req = partitioned(&h, SECOND_DISK, "nova");
    let id = req.install_id;
    let setup = req.layout.partition(Role::Setup).unwrap();
    // Simula partição que nunca chegou a ser criada (ou já sumiu) no disco registrado.
    {
        let mut l = h.sys.lsblk.lock().unwrap();
        let disk = l["blockdevices"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|d| d["path"] == "/dev/nvme1n1")
            .unwrap();
        disk["children"]
            .as_array_mut()
            .unwrap()
            .retain(|p| p["partuuid"] != setup.partuuid.to_string());
    }
    let before = h.sys.disk_commands().len();
    h.ok::<Value>(&Request::DeletePartition {
        install_id: id,
        role: Role::Setup,
    });
    assert_eq!(
        h.sys.disk_commands().len(),
        before,
        "sem sgdisk para partição já ausente"
    );
    let reg = h.registry(id);
    assert!(
        reg["partitions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["role"] != "setup")
    );
}

#[test]
fn argv_operation_must_match_the_request() {
    let h = Harness::new();
    let resolve = |p: &Path| Ok(p.to_path_buf());
    let ctx = Ctx {
        exec: &h.sys,
        registry_dir: h.dir.path().join("lib"),
        mount_base: h.dir.path().join("run"),
        polkit_rules_dir: h.dir.path().join("polkit"),
        caller_uid: 1000,
        caller_gid: 1000,
        resolve: &resolve,
        sleep: &|_| {},
        allow_loop_devices: false,
    };
    let req = Request::Forget {
        install_id: Uuid::from_u128(1),
    };
    match handle(&ctx, Flavor::Admin, "partition", &req) {
        Response::Erro { message } => assert!(message.contains("não é a do pedido"), "{message}"),
        Response::Ok { .. } => panic!("aceitou argv diferente do pedido"),
    }
}

#[test]
fn mount_checks_the_marker_and_the_parent_disk() {
    let h = Harness::new();
    let req = partitioned(&h, SECOND_DISK, "nova");
    let id = req.install_id;
    let mounted: winplay_proto::helper::MountResult = h.ok(&Request::Mount {
        install_id: id,
        role: Role::Setup,
        read_only: false,
    });
    assert!(mounted.path.ends_with("/wpsetup"), "{}", mounted.path);
    let mount_cmd = h
        .sys
        .mutations()
        .into_iter()
        .rev()
        .find(|c| c.program == "mount")
        .unwrap();
    assert!(
        mount_cmd.to_string().contains("uid=1000,gid=1000"),
        "{mount_cmd}"
    );
    h.ok::<Value>(&Request::Umount {
        install_id: id,
        role: Role::Setup,
    });

    // ESP só para uso interno do helper.
    let msg = h.refused(
        Flavor::Admin,
        &Request::Mount {
            install_id: id,
            role: Role::Esp,
            read_only: true,
        },
    );
    assert!(msg.contains("não pode ser montada"), "{msg}");

    // Um pendrive com o mesmo PARTUUID e um marcador forjado não passa.
    let setup = req.layout.partition(Role::Setup).unwrap().partuuid;
    {
        let mut l = h.sys.lsblk.lock().unwrap();
        let disks = l["blockdevices"].as_array_mut().unwrap();
        let nvme = disks
            .iter_mut()
            .find(|d| d["path"] == "/dev/nvme1n1")
            .unwrap();
        nvme["children"]
            .as_array_mut()
            .unwrap()
            .retain(|p| p["partuuid"] != setup.to_string());
        let usb = disks.iter_mut().find(|d| d["path"] == "/dev/sda").unwrap();
        usb["children"][0]["partuuid"] = json!(setup.to_string());
        usb["children"][0]["mountpoints"] = json!([null]);
    }
    let msg = h.refused(
        Flavor::Admin,
        &Request::Mount {
            install_id: id,
            role: Role::Setup,
            read_only: false,
        },
    );
    assert!(msg.contains("não está no disco registrado"), "{msg}");
}

#[test]
fn existing_esp_fallback_is_backed_up_once_and_restored() {
    let h = Harness::new();
    let boot = h.dir.path().join("boot");
    fs::create_dir_all(boot.join("EFI/BOOT")).unwrap();
    fs::write(boot.join("EFI/BOOT/BOOTX64.EFI"), b"limine").unwrap();
    h.sys.set_mountpoint(
        "11111111-0000-4000-8000-000000000001",
        Some(&boot.to_string_lossy()),
    );

    let req = partitioned(&h, LINUX_DISK, "existente");
    let id = req.install_id;
    let marker: Value =
        serde_json::from_slice(&fs::read(boot.join("winplay.marker")).unwrap()).unwrap();
    assert_eq!(marker["criado_por_winplay"], false);

    let first: winplay_proto::helper::EspBackupResult =
        h.ok(&Request::EspBackup { install_id: id });
    assert!(first.sha256.is_some());
    // O bcdboot sobrescreve o fallback e cria \EFI\Microsoft.
    fs::write(boot.join("EFI/BOOT/BOOTX64.EFI"), b"bootmgfw").unwrap();
    fs::create_dir_all(boot.join("EFI/Microsoft/Boot")).unwrap();
    // Um segundo backup não pode trocar o original pelo do Windows.
    let second: winplay_proto::helper::EspBackupResult =
        h.ok(&Request::EspBackup { install_id: id });
    assert_eq!(second.sha256, first.sha256);

    h.ok::<Value>(&Request::EspRestore { install_id: id });
    assert_eq!(
        fs::read(boot.join("EFI/BOOT/BOOTX64.EFI")).unwrap(),
        b"limine"
    );

    h.ok::<Value>(&Request::RemoveEspDir { install_id: id });
    assert!(
        !boot.join("EFI/Microsoft").exists(),
        "o winplay criou \\EFI\\Microsoft e apaga"
    );
    assert!(!boot.join("winplay.marker").exists());
    assert!(
        boot.join("EFI/BOOT/BOOTX64.EFI").exists(),
        "o resto da ESP do Linux fica"
    );
}

#[test]
fn existing_esp_with_another_windows_is_refused() {
    let h = Harness::new();
    let boot = h.dir.path().join("boot");
    fs::create_dir_all(boot.join("EFI/Microsoft/Boot")).unwrap();
    fs::write(boot.join("EFI/Microsoft/Boot/BCD"), b"bcd").unwrap();
    h.sys.set_mountpoint(
        "11111111-0000-4000-8000-000000000001",
        Some(&boot.to_string_lossy()),
    );
    let (req, _) = planned(LINUX_DISK, "existente");
    let msg = h.refused(Flavor::Admin, &Request::Partition(Box::new(req)));
    assert!(msg.contains("outro Windows"), "{msg}");
    assert!(h.sys.disk_commands().is_empty());
}

#[test]
fn boot_entries_keep_the_linux_first() {
    let h = Harness::new();
    let req = partitioned(&h, SECOND_DISK, "nova");
    let id = req.install_id;

    let entry: EntryResult = h.ok(&Request::EfiEntry { install_id: id });
    assert_eq!(entry.saved_boot_order, [1, 0]);
    assert_eq!(
        h.sys.efi.lock().unwrap().order,
        [1, 0],
        "--create-only não muda a BootOrder"
    );
    // Chamar de novo devolve a mesma entrada.
    let again: EntryResult = h.ok(&Request::EfiEntry { install_id: id });
    assert_eq!(again.entry, entry.entry);

    let next: u16 = h.ok(&Request::Bootnext {
        install_id: id,
        target: BootTarget::Setup,
    });
    assert_eq!(next, entry.entry);
    assert_eq!(h.sys.efi.lock().unwrap().next, Some(entry.entry));

    // O bcdboot cria o Windows Boot Manager em primeiro lugar.
    let esp = req.layout.partition(Role::Esp).unwrap().partuuid;
    {
        let mut efi = h.sys.efi.lock().unwrap();
        efi.entries.insert(
            7,
            (
                "Windows Boot Manager".into(),
                format!("HD(2,GPT,{esp},0x800,0x96000)/\\EFI\\Microsoft\\Boot\\bootmgfw.efi"),
            ),
        );
        efi.order.insert(0, 7);
    }
    let order: Vec<u16> = h.ok(&Request::Bootorder { install_id: id });
    assert_eq!(
        order,
        [1, 0, 7],
        "Linux de volta em primeiro, Windows no fim"
    );

    let windows: u16 = h.ok(&Request::Bootnext {
        install_id: id,
        target: BootTarget::Windows,
    });
    assert_eq!(windows, 7);

    h.ok::<Value>(&Request::RemoveEntry {
        install_id: id,
        windows: false,
    });
    assert!(!h.sys.efi.lock().unwrap().entries.contains_key(&entry.entry));
}

#[test]
fn remove_entry_accepts_firmware_renamed_uefi_os_for_wpsetup() {
    let h = Harness::new();
    let req = partitioned(&h, SECOND_DISK, "nova");
    let id = req.install_id;
    let setup_uuid = req.layout.partition(Role::Setup).unwrap().partuuid;

    let entry: EntryResult = h.ok(&Request::EfiEntry { install_id: id });
    h.sys.efi.lock().unwrap().entries.insert(
        entry.entry,
        (
            "UEFI OS".into(),
            format!("HD(4,GPT,{setup_uuid},0x1909e800,0x1200000)/\\EFI\\BOOT\\BOOTX64.EFI0000424f"),
        ),
    );

    h.ok::<Value>(&Request::RemoveEntry {
        install_id: id,
        windows: false,
    });
    assert!(!h.sys.efi.lock().unwrap().entries.contains_key(&entry.entry));
}

#[test]
fn remove_entry_refuses_reused_bootnum_pointing_elsewhere() {
    let h = Harness::new();
    let req = partitioned(&h, SECOND_DISK, "nova");
    let id = req.install_id;

    let entry: EntryResult = h.ok(&Request::EfiEntry { install_id: id });
    h.sys.efi.lock().unwrap().entries.insert(
        entry.entry,
        (
            "Outro SO".into(),
            "HD(1,GPT,aaaaaaaa-0000-4000-8000-000000000001,0x800,0x200000)/\\EFI\\BOOT\\BOOTX64.EFI".into(),
        ),
    );

    let err = h.refused(
        Flavor::Admin,
        &Request::RemoveEntry {
            install_id: id,
            windows: false,
        },
    );
    assert!(
        err.contains("não é mais a da WPSETUP"),
        "mensagem inesperada: {err}"
    );
    assert!(h.sys.efi.lock().unwrap().entries.contains_key(&entry.entry));
}

#[test]
fn delete_partition_checks_the_marker_first() {
    let h = Harness::new();
    let req = partitioned(&h, SECOND_DISK, "nova");
    let id = req.install_id;
    let setup = req.layout.partition(Role::Setup).unwrap();

    h.ok::<Value>(&Request::DeletePartition {
        install_id: id,
        role: Role::Setup,
    });
    let last: Vec<String> = h.sys.disk_commands().into_iter().rev().take(2).collect();
    assert_eq!(
        last[1],
        format!("sgdisk --delete={} {SECOND_DISK}", setup.number)
    );
    let reg = h.registry(id);
    assert!(
        reg["partitions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["role"] != "setup")
    );

    // Sem marcador válido, nada é apagado.
    let target = req.layout.partition(Role::Target).unwrap();
    let device = h
        .sys
        .device_of(&format!("/dev/disk/by-partuuid/{}", target.partuuid));
    h.sys.put_file(&device, "winplay.marker", b"{}");
    let before = h.sys.disk_commands().len();
    let msg = h.refused(
        Flavor::Admin,
        &Request::DeletePartition {
            install_id: id,
            role: Role::Target,
        },
    );
    assert!(msg.contains("marcador inválido"), "{msg}");
    assert_eq!(h.sys.disk_commands().len(), before);
}

// ---------------------------------------------------------------------------
// Fluxo completo: o Installer do core chama o helper via "pkexec", e a ponte
// entrega o pedido a esta biblioteca rodando sobre o sistema simulado.
// ---------------------------------------------------------------------------

struct Bridge<'a> {
    h: &'a Harness,
}

impl Bridge<'_> {
    fn fake_tool(&self, cmd: &Cmd) -> Option<Output> {
        let args: Vec<&str> = cmd.args.iter().map(String::as_str).collect();
        let touch = |p: &Path, content: &[u8]| {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, content).unwrap();
        };
        match (cmd.program.as_str(), args.first().copied()) {
            ("7z", Some("x")) => {
                let out = PathBuf::from(args.iter().find_map(|a| a.strip_prefix("-o")).unwrap());
                for f in [
                    "efi/boot/bootx64.efi",
                    "efi/microsoft/boot/bcd",
                    "boot/boot.sdi",
                    "sources/boot.wim",
                    "sources/install.wim",
                ] {
                    touch(&out.join(f), f.as_bytes());
                }
                Some(Output::ok(""))
            }
            ("wimlib-imagex", Some("export")) => {
                touch(Path::new(args[3]), b"exported");
                Some(Output::ok(""))
            }
            ("wimlib-imagex", Some("split")) => {
                let swm = Path::new(args[2]);
                touch(swm, b"part1");
                touch(&swm.with_file_name("install2.swm"), b"part2");
                Some(Output::ok(""))
            }
            ("wimlib-imagex", _) => Some(Output::ok("")),
            _ => None,
        }
    }
}

impl Executor for Bridge<'_> {
    fn run(&self, cmd: &Cmd) -> Result<Output, ExecError> {
        if let Some(out) = self.fake_tool(cmd) {
            self.h.sys.log.lock().unwrap().push(cmd.clone());
            return Ok(out);
        }
        if cmd.program != "pkexec" {
            return self.h.sys.run(cmd);
        }
        let flavor = if cmd.args[0].ends_with("-session") {
            Flavor::Session
        } else {
            Flavor::Admin
        };
        let req: Request = serde_json::from_str(cmd.stdin.as_deref().unwrap()).unwrap();
        assert_eq!(cmd.args[1], req.op());
        let resp = self.h.call(flavor, &req);
        Ok(Output::ok(serde_json::to_string(&resp).unwrap()))
    }
}

#[test]
fn full_install_flow_from_plan_to_finalize() {
    use winplay_core::helper::{Helper, HelperPaths};
    use winplay_core::install::{Installer, Progress};
    use winplay_core::render::Secrets;
    use winplay_core::state::{Fase, StateStore};

    let h = Harness::new();
    let (req, _) = planned(SECOND_DISK, "nova");
    materialize(&h, &req);

    // Reconstrói o ConfirmedPlan do mesmo jeito que o `planned` (mesmos IDs).
    let yaml = format!(
        "alvo:\n  disco: {SECOND_DISK}\n  modo: espaco-livre\n  tamanho: 100G\n  esp: nova\nwindows:\n  iso: /w.iso\n  edicao: Windows 11 Pro\n  usuario: jogador\n"
    );
    let config = Config::parse(&yaml).unwrap();
    let host = FakeHost::new()
        .link(SECOND_DISK, "/dev/nvme1n1")
        .file("/sys/firmware/efi/x", "")
        .file("/sys/class/tpm/tpm0/tpm_version_major", "2")
        .file(
            "/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c",
            vec![6, 0, 0, 0, 1],
        )
        .file(
            "/proc/cpuinfo",
            "model name: AMD Ryzen 7 5700X3D\nflags: sse4_2 popcnt\n",
        );
    let probe = FakeSystem::new();
    let plan = plan::build(
        Env {
            exec: &probe,
            host: &host,
        },
        &FakeIso,
        &config,
        PlanOptions::default(),
        &mut SequentialIds(0x100),
    );
    let (label, size) = plan.format_target().unwrap();
    let size = size.to_string();
    let confirmed = plan::confirm(
        plan,
        Confirmation {
            label,
            size: &size,
            accept_data_loss: false,
        },
    )
    .unwrap();

    let bridge = Bridge { h: &h };
    let helper = Helper {
        exec: &bridge,
        paths: HelperPaths {
            admin: "/usr/lib/winplay/winplay-helper".into(),
            session: "/usr/lib/winplay/winplay-helper-session".into(),
        },
    };
    let store = StateStore::new(h.dir.path().join("state"));
    let messages = Mutex::new(Vec::new());
    let progress = |m: &str| messages.lock().unwrap().push(m.to_string());
    let installer = Installer {
        env: Env {
            exec: &bridge,
            host: &host,
        },
        helper: &helper,
        store: &store,
        cache_dir: h.dir.path().join("cache"),
        progress: &progress,
        cancel: winplay_proto::exec::CancelToken::new(),
    };
    let secrets = Secrets {
        senha: Some(zeroize::Zeroizing::new("abc".into())),
        wifi_senha: None,
    };

    let mut state = installer
        .start(&confirmed, &config, "hash".into(), &secrets)
        .unwrap();
    assert_eq!(state.fase, Fase::Armado);
    assert!(
        state.checksums.contains_key("sources/install.swm"),
        "{:?}",
        state.checksums
    );
    assert!(state.checksums.contains_key("sources/install2.swm"));
    assert_eq!(state.boot_order_salva.as_deref(), Some(&[1, 0][..]));
    assert!(
        !h.dir
            .path()
            .join("cache")
            .join(state.install_id.to_string())
            .exists(),
        "o payload com a senha some"
    );

    // A WPSETUP recebeu os arquivos de boot e a imagem dividida.
    let setup = req.layout.partition(Role::Setup).unwrap();
    let setup_dev = h
        .sys
        .device_of(&format!("/dev/disk/by-partuuid/{}", setup.partuuid));
    for f in [
        "efi/boot/bootx64.efi",
        "boot/boot.sdi",
        "sources/boot.wim",
        "sources/install.swm",
    ] {
        assert!(h.sys.file(&setup_dev, f).is_some(), "{f} na WPSETUP");
    }
    // O boot.wim recebeu o payload via `wimlib-imagex update`, pelo stdin.
    let update = h
        .sys
        .log
        .lock()
        .unwrap()
        .iter()
        .find(|c| c.args.first().map(String::as_str) == Some("update"))
        .cloned()
        .unwrap();
    assert!(
        update
            .stdin
            .as_deref()
            .unwrap()
            .contains("/Windows/System32/startnet.cmd")
    );
    assert_eq!(
        h.sys.efi.lock().unwrap().next,
        state.setup_entry,
        "BootNext na WPSETUP"
    );

    // O Linux sobe antes do WinPE rodar: nada de status ainda.
    assert_eq!(installer.check(&mut state).unwrap(), Progress::Armed);

    // O Windows termina: status provisionado na WPSETUP e a entrada do Windows na ESP.
    h.sys.put_file(
        &setup_dev,
        "winplay/status.json",
        "\u{feff}{\"fase\":\"provisionado\",\"etapas\":[]}".as_bytes(),
    );
    h.sys
        .put_file(&setup_dev, "winplay/logs/provision.log", b"ok");
    let esp = req.layout.partition(Role::Esp).unwrap().partuuid;
    {
        let mut efi = h.sys.efi.lock().unwrap();
        efi.entries.insert(
            9,
            (
                "Windows Boot Manager".into(),
                format!("HD(2,GPT,{esp},0x800,0x96000)/\\EFI\\Microsoft\\Boot\\bootmgfw.efi"),
            ),
        );
        efi.order = vec![1, 0, 9];
    }
    assert_eq!(installer.check(&mut state).unwrap(), Progress::Finished);
    assert_eq!(state.fase, Fase::Finalizado);
    assert!(
        store.logs_dir().join("provision.log").exists(),
        "logs copiados antes de apagar a WPSETUP"
    );
    assert!(
        !h.sys
            .efi
            .lock()
            .unwrap()
            .entries
            .contains_key(&state.setup_entry.unwrap_or(2)),
        "entrada da WPSETUP removida"
    );
    assert_eq!(h.sys.efi.lock().unwrap().order, [1, 0, 9], "Linux primeiro");
    let reg = h.registry(state.install_id);
    assert!(
        reg["partitions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["role"] != "setup"),
        "WPSETUP apagada"
    );
    assert!(store.load().unwrap().unwrap().fase == Fase::Finalizado);

    // Uninstall: entrada do Windows, GAMEWIN, MSR e a ESP nova somem; o registro também.
    let before = h.sys.disk_commands().len();
    installer.uninstall(&state).unwrap();
    let deleted: Vec<String> = h.sys.disk_commands()[before..]
        .iter()
        .filter(|c| c.starts_with("sgdisk --delete="))
        .cloned()
        .collect();
    let number = |role| req.layout.partition(role).unwrap().number;
    assert_eq!(
        deleted,
        [Role::Target, Role::Msr, Role::Esp]
            .map(|r| format!("sgdisk --delete={} {SECOND_DISK}", number(r)))
    );
    assert!(
        !h.sys.efi.lock().unwrap().entries.contains_key(&9),
        "entrada do Windows removida"
    );
    assert_eq!(h.sys.efi.lock().unwrap().order, [1, 0]);
    assert!(
        !h.dir
            .path()
            .join("lib")
            .join(format!("{}.json", state.install_id))
            .exists()
    );
    assert!(store.load().unwrap().is_none());
}
