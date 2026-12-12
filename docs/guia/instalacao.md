# Instalação no Linux

Os pacotes pré-compilados para Linux `x86_64` ficam disponíveis na página de [Releases no GitHub](https://github.com/DiogoGraciano/winplay/releases) em três formatos: **`.deb`**, **`.AppImage`** e **`.tar.gz`**.

::: danger Nunca rode `winplay` ou `winplay-gui` com `sudo`
Os dois binários **recusam iniciar como root**. Apenas os dois helpers pequenos em `/usr/lib/winplay` recebem privilégios pontuais via `pkexec`, com autorização explícita por política polkit e validação rigorosa de cada operação.
:::

## 1. Debian, Ubuntu, Mint e derivados (`.deb`)

Este é o método mais integrado porque o pacote declara todas as dependências de sistema e instala os binários, os helpers privilegiados e o atalho `.desktop` de uma só vez.

1. Baixe `winplay_<versao>_amd64.deb` da última release.
2. Instale com o `apt` (ele resolve as dependências automaticamente):

```sh
sudo apt install ./winplay_*_amd64.deb
```

Isso instala:
- `/usr/bin/winplay` e `/usr/bin/winplay-gui`
- `/usr/lib/winplay/winplay-helper` e `/usr/lib/winplay/winplay-helper-session`
- `/usr/share/polkit-1/actions/org.winplay.policy`
- `/usr/share/applications/winplay-gui.desktop` e o ícone SVG

## 2. AppImage portátil (`.AppImage`)

O AppImage funciona em qualquer distro Linux `x86_64` com FUSE e as ferramentas de sistema descritas em [Requisitos](/guia/requisitos).

1. Dê permissão de execução ao arquivo baixado:

```sh
chmod +x winplay-*-x86_64.AppImage
```

2. **Execute normalmente:** na primeira instalação (ou ao clicar em **Corrigir** no **Diagnóstico** / rodar `winplay doctor --fix`), o **Winplay** detecta automaticamente que os helpers ainda não estão em `/usr/lib/winplay`, pede sua senha via `pkexec` e os instala para você.

Se preferir instalar os helpers antes manualmente (uma única vez):

```sh
./winplay-*-x86_64.AppImage --install-helpers
```

::: info Por que os helpers ficam em `/usr/lib/winplay`?
Um AppImage roda montado em um caminho temporário do usuário (`/tmp/.mount_...` via FUSE). Por segurança, o `polkit` exige que os binários alvo de `org.freedesktop.policykit.exec.path` estejam em caminhos fixos de root (`/usr/lib/winplay/winplay-helper` e `/usr/lib/winplay/winplay-helper-session`) e a política em `/usr/share/polkit-1/actions/org.winplay.policy`. Tanto o botão **Corrigir**, quanto a tela **Instalação** e o comando `--install-helpers` copiam apenas esses 3 arquivos para um diretório temporário comum e instalam via `pkexec`.
:::

3. Uso pelo terminal com o AppImage:
   - **Interface gráfica:** `./winplay-*-x86_64.AppImage` (ou com `--assistente` / `--config <arquivo>`)
   - **CLI via AppImage:** `./winplay-*-x86_64.AppImage --cli doctor` (qualquer subcomando do `winplay` após `--cli`)

## 3. Arquivo genérico (`.tar.gz`)

Para outras distros ou extração manual:

```sh
tar -xzf winplay-*-linux-x86_64.tar.gz
sudo cp -a winplay-linux-x86_64/usr/. /usr/
```

Lembre-se de conferir se as dependências de runtime listadas em [Requisitos](/guia/requisitos) estão instaladas (`winplay doctor`).

## 4. Arch Linux (`PKGBUILD`)

O repositório inclui um `PKGBUILD` em `packaging/arch/PKGBUILD`. A partir da raiz de um clone do projeto ou com o tarball fonte:

```sh
cd packaging/arch
makepkg -si
```

## 5. Compilando do código-fonte

Para compilar localmente com o toolchain Rust fixado em `rust-toolchain.toml`:

1. Instale as bibliotecas de desenvolvimento exigidas pelo GPUI (exemplo Debian/Ubuntu):

```sh
sudo apt install -y pkg-config libfontconfig1-dev libfreetype-dev \
  libwayland-dev libx11-dev libxcb1-dev libxcb-render0-dev \
  libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev \
  libxkbcommon-x11-dev libvulkan-dev
```

2. Compile e instale:

```sh
git clone https://github.com/DiogoGraciano/winplay.git
cd winplay
cargo build --release --locked
sudo PREFIX=/usr packaging/install.sh
```

Para testar sem instalar tudo, lembre-se de que comandos que apenas leem o sistema (como `winplay plan` ou `winplay doctor`) funcionam direto via `cargo run -p winplay-cli -- doctor`, enquanto operações com root (`install`, `play`, `uninstall`) exigem que os helpers do Winplay estejam em `/usr/lib/winplay`.

## Verificando o download (SHA-256)

Todas as releases acompanham o arquivo `SHA256SUMS.txt`. Depois de baixar os arquivos na mesma pasta, confira a integridade:

```sh
sha256sum -c --ignore-missing SHA256SUMS.txt
```
