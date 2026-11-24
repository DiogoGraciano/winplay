//! Perguntas no terminal.

use std::io::{self, BufRead, Write};

use anyhow::{Result, bail};
use zeroize::Zeroizing;

pub fn line(question: &str) -> Result<String> {
    print!("{question}");
    io::stdout().flush()?;
    let mut answer = String::new();
    if io::stdin().lock().read_line(&mut answer)? == 0 {
        bail!("entrada fechada");
    }
    Ok(answer.trim().to_string())
}

/// Senha sem eco, digitada duas vezes.
pub fn new_password(what: &str) -> Result<Zeroizing<String>> {
    for _ in 0..3 {
        let first = Zeroizing::new(rpassword::prompt_password(format!("{what}: "))?);
        if first.is_empty() {
            println!(
                "A senha não pode ser vazia (use `senha: vazia` no winplay.yaml para não ter senha)."
            );
            continue;
        }
        let second = Zeroizing::new(rpassword::prompt_password(format!("{what} de novo: "))?);
        if *first == *second {
            return Ok(first);
        }
        println!("As senhas não conferem.");
    }
    bail!("senha não confirmada")
}
