//! `winplay-helper`: operações de root, com senha (ação polkit `org.winplay.helper`).

fn main() -> std::process::ExitCode {
    winplay_helper::run_main(winplay_helper::Flavor::Admin)
}
