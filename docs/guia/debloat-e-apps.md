# Debloat e aplicativos

O **Winplay** aplica o debloat de forma **declarativa e segura** durante a primeira entrada no Windows (`provision.ps1`), removendo apenas pacotes Appx opcionais e preservando tudo o que jogos, lojas e anti-cheats precisam.

![Perfis, selects e resumo ao vivo do debloat no Passo 5](/screenshots/assistente-05-debloat.png)

## Perfis de debloat (`debloat.perfil`)

Os perfis são **cumulativos** e vêm das listas embutidas em `templates/windows/debloat-*.txt`:

### `minimo`
Remove apenas bloatware óbvio de consumo:
- `Microsoft.BingNews`, `Microsoft.BingWeather`, `Microsoft.BingSearch`
- `Microsoft.GetHelp`, `Microsoft.Getstarted`, `Microsoft.WindowsFeedbackHub`
- `Microsoft.MicrosoftOfficeHub`, `Microsoft.MicrosoftSolitaireCollection`, `Clipchamp.Clipchamp`
- `Microsoft.549981C3F5F10` (Cortana), `Microsoft.People`, `Microsoft.WindowsMaps`
- `Microsoft.PowerAutomateDesktop`, `Microsoft.Todos`, `Microsoft.MicrosoftJournal`
- `Microsoft.OutlookForWindows`, `Microsoft.Windows.DevHome`
- `Microsoft.Copilot`, `Microsoft.Windows.Ai.Copilot.Provider`
- `MSTeams`, `MicrosoftTeams`, `MicrosoftCorporationII.MicrosoftFamily`

### `gamer` (padrão)
Inclui tudo de **`minimo`** mais utilitários que não servem num PC focado em jogos:
- `Microsoft.YourPhone`, `MicrosoftWindows.CrossDevice`, `MicrosoftCorporationII.QuickAssist`
- `Microsoft.ZuneMusic`, `Microsoft.ZuneVideo`, `Microsoft.SkypeApp`
- `Microsoft.MixedReality.Portal`, `Microsoft.Microsoft3DViewer`, `Microsoft.Print3D`
- `Microsoft.Wallet`, `Microsoft.Messaging`, `Microsoft.OneConnect`
- `Microsoft.XboxSpeechToTextOverlay` (legado), `Microsoft.XboxGameOverlay` (overlay legado)

### `agressivo`
Inclui **`gamer` + `minimo`** e também remove aplicativos nativos dispensáveis:
- `Microsoft.XboxGamingOverlay` (**Game Bar** — `Win+G`)
- `Microsoft.GamingApp` (**app Xbox**) e `Microsoft.XboxApp`
- `Microsoft.WindowsAlarms`, `Microsoft.WindowsSoundRecorder`, `Microsoft.WindowsCamera`
- `Microsoft.MicrosoftStickyNotes`, `Microsoft.WindowsCalculator`, `Microsoft.Windows.Photos`
- `Microsoft.WindowsCommunicationsApps` (Email e Calendário), `Microsoft.ScreenSketch`
- `MicrosoftWindows.Client.WebExperience` (**Widgets**)

::: warning Sobre remover a Game Bar no perfil `agressivo`
O BattlEye e a maioria dos anti-cheats não dependem da Game Bar (`Microsoft.XboxGamingOverlay`), mas sem ela apertar `Win+G` ou o botão Xbox do controle faz o Windows exibir o aviso *"você precisa de um novo aplicativo para abrir este link ms-gamingoverlay"*. Se quiser continuar usando a Game Bar no perfil `agressivo`, adicione `Microsoft.XboxGamingOverlay` em `debloat.manter`.
:::

## Lista branca protegida (nunca removida)

Independentemente do perfil ou do que você colocar em `debloat.remover`, o Winplay **nunca remove** os pacotes da lista branca (`templates/windows/debloat-keep.txt`):

- **Microsoft Store e `winget`:** `Microsoft.DesktopAppInstaller`, `Microsoft.WindowsStore`, `Microsoft.StorePurchaseApp`, `Microsoft.Services.Store.Engagement*`
- **Segurança:** `Microsoft.SecHealthUI`, `Microsoft.Windows.SecHealthUI` (Windows Security / Defender)
- **Runtimes de jogos:** `Microsoft.VCLibs*`, `Microsoft.UI.Xaml*`, `Microsoft.NET*`, `Microsoft.WindowsAppRuntime*`, `Microsoft.WinAppRuntime*`
- **Xbox necessário para jogos e anti-cheats:** `Microsoft.XboxIdentityProvider`, `Microsoft.GamingServices`, `Microsoft.Xbox.TCUI`
- **Codecs de vídeo e imagem:** `Microsoft.*VideoExtension*`, `Microsoft.*ImageExtension*`, `Microsoft.WebMediaExtensions`, `Microsoft.HEVCVideoExtension*`
- **Shell do Windows e busca:** `StartMenuExperienceHost`, `ShellExperienceHost`, `Search*`, `Edge*`, `immersivecontrolpanel`, `Windows.*`, etc.

## Exceções: `manter` e `remover`

Você pode refinar qualquer perfil com padrões estilo curinga do PowerShell (`-like`, sem distinção de maiúsculas/minúsculas):

```yaml
debloat:
  perfil: agressivo
  manter:
    - Microsoft.WindowsCalculator
    - Microsoft.ScreenSketch
    - Microsoft.XboxGamingOverlay
  remover:
    - Microsoft.Paint
```

Na **GUI (Passo 5)**, **Manter** e **Remover também** são selects pesquisáveis (com opção de edição manual) e o cartão **Resumo do que o debloat vai fazer** calcula e mostra ao vivo a lista exata de pacotes removidos e mantidos antes de você avançar.

::: tip Conflito entre `manter` e `remover`
Se o mesmo padrão aparecer em `manter` e em `remover`, o Winplay emite um aviso no plano e **prevalece `manter`**. Padrões protegidos pela lista branca continuam protegidos mesmo que estejam em `remover`.
:::

## Instalando aplicativos (`apps`)

Cada item de `apps` no `winplay.yaml` pode ser instalado por **`winget`** ou por **URL HTTPS verificada com SHA-256**:

```yaml
apps:
  - winget: Valve.Steam
  - winget: Discord.Discord
  - winget: Microsoft.VCRedist.2015+.x64
  - url: https://exemplo.com/instalador.exe
    sha256: 0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
    args: /S
```

- **Apps `winget`:** são baixados no provisionamento pelo próprio `winget` (sem necessidade de manter instaladores na `WPSETUP`). Na GUI, há um select com IDs populares como `Valve.Steam`, `Discord.Discord`, `EpicGames.EpicGamesLauncher`, `ElectronicArts.EADesktop`, `Ubisoft.Connect`, `OBSProject.OBSStudio`, `Guru3D.Afterburner`, `Nvidia.GeForceExperience` e outros.
- **Apps `url` + `sha256`:** exigem `https://` e exatamente 64 dígitos hexadecimais de hash SHA-256. São baixados e conferidos por hash no Linux durante a Fase 3 (ou conferidos antes de executar) e preservados quando você edita a configuração na GUI.
