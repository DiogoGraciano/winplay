//! `winplay-helper-session`: só `bootnext` para o Windows e `umount`, sem senha numa
//! sessão local ativa (ação polkit `org.winplay.session`, spec seção 11).

fn main() -> std::process::ExitCode {
    winplay_helper::run_main(winplay_helper::Flavor::Session)
}
