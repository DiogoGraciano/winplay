---
layout: home

hero:
  name: Winplay
  text: Windows enxuto para jogos, gerenciado do Linux
  tagline: Instale um Windows 11 dedicado em bare metal diretamente do Linux e abra jogos com anti-cheat de kernel em um comando ou clique.
  image:
    src: /logo.svg
    alt: Winplay
  actions:
    - theme: brand
      text: Começar agora
      link: /guia/inicio-rapido
    - theme: alt
      text: Tour pela interface
      link: /guia/interface-grafica
    - theme: alt
      text: Instalar no Linux
      link: /guia/instalacao
    - theme: alt
      text: Ver no GitHub
      link: https://github.com/DiogoGraciano/winplay

features:
  - icon: 🐧
    title: 100% preparado no Linux
    details: Sem pen drive de boot, sem VM e sem mexer no instalador manualmente. A preparação lê sua ISO oficial do Windows 11 direto no Linux.
  - icon: 🛡️
    title: Segurança de disco rígida
    details: Operações privilegiadas passam por helpers fechados via pkexec, marcadores de partição e bloqueio incondicional do disco do sistema Linux.
  - icon: 🖥️
    title: Interface gráfica e CLI
    details: Use o assistente visual em GPUI com selects pesquisáveis e seletor de arquivos nativo, ou controle tudo por terminal e winplay.yaml.
  - icon: 🧹
    title: Debloat transparente
    details: Perfis Mínimo, Gamer e Agressivo com lista branca imutável (Store, winget, Xbox Identity/Gaming Services) e prévia exata antes de instalar.
  - icon: 🎮
    title: Biblioteca compartilhada
    details: Baixe e atualize jogos direto do Linux com winplay sync (steamcmd) numa partição GAMES NTFS compartilhada com o Windows.
  - icon: 🔄
    title: Ida e volta automática
    details: Reinicie ou hiberne o Linux para entrar direto no jogo (ou no Steam Big Picture). Quando o jogo fecha, o PC volta ao Linux sozinho.
---
