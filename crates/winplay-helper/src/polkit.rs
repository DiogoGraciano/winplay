//! Regra polkit do `winplay-helper-session` (spec, seção 11).

use std::fs;

use crate::{Ctx, IoContext, Result, refuse};

pub const RULE_FILE: &str = "49-winplay.rules";

pub(crate) fn rule(user: &str) -> String {
    format!(
        "// Gerado pelo winplay doctor --fix. Libera só o winplay-helper-session\n\
         // (bootnext para o Windows e umount), só para {user}, só em sessão local ativa.\n\
         polkit.addRule(function(action, subject) {{\n\
         \x20   if (action.id == \"org.winplay.session\" && subject.user == \"{user}\" && subject.local && subject.active) {{\n\
         \x20       return polkit.Result.YES;\n\
         \x20   }}\n\
         }});\n"
    )
}

pub(crate) fn install_rule(ctx: &Ctx<'_>, user: &str) -> Result<()> {
    let valid = !user.is_empty()
        && user.len() <= 32
        && user
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
        && !user.starts_with('-');
    if !valid {
        return refuse(format!("`{user}` não é um nome de usuário válido"));
    }
    let uid_of_user = fs::read_to_string("/etc/passwd").ok().and_then(|p| {
        p.lines()
            .map(|l| l.split(':').collect::<Vec<_>>())
            .find(|f| f.len() > 2 && f[0] == user)
            .and_then(|f| f[2].parse::<u32>().ok())
    });
    if uid_of_user != Some(ctx.caller_uid) {
        return refuse("a regra só pode ser instalada para o próprio usuário que pediu");
    }
    fs::create_dir_all(&ctx.polkit_rules_dir)
        .ctx(|| "criando o diretório de regras do polkit".into())?;
    let path = ctx.polkit_rules_dir.join(RULE_FILE);
    fs::write(&path, rule(user)).ctx(|| format!("gravando {}", path.display()))
}
