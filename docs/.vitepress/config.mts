import { defineConfig } from 'vitepress'

export default defineConfig({
  base: '/winplay/',
  lang: 'pt-BR',
  title: 'Winplay',
  description: 'Instale e abra um Windows 11 enxuto para jogos a partir do Linux',
  srcExclude: ['spec.md'],
  cleanUrls: true,
  lastUpdated: true,
  appearance: 'dark',

  head: [
    ['link', { rel: 'icon', type: 'image/svg+xml', href: '/winplay/logo.svg' }],
    ['meta', { name: 'theme-color', content: '#0B101B' }],
  ],

  themeConfig: {
    logo: '/logo.svg',
    siteTitle: 'Winplay',

    search: {
      provider: 'local',
      options: {
        translations: {
          button: {
            buttonText: 'Buscar',
            buttonAriaLabel: 'Buscar na documentação',
          },
          modal: {
            noResultsText: 'Nenhum resultado encontrado para',
            resetButtonTitle: 'Limpar busca',
            footer: {
              selectText: 'selecionar',
              navigateText: 'navegar',
              closeText: 'fechar',
            },
          },
        },
      },
    },

    nav: [
      { text: 'Guia', link: '/guia/inicio-rapido', activeMatch: '/guia/' },
      { text: 'Referência', link: '/referencia/comandos', activeMatch: '/referencia/' },
      { text: 'Releases', link: 'https://github.com/DiogoGraciano/winplay/releases' },
    ],

    sidebar: [
      {
        text: 'Começando',
        items: [
          { text: 'O que é o Winplay', link: '/guia/o-que-e' },
          { text: 'Requisitos e diagnóstico', link: '/guia/requisitos' },
          { text: 'Instalação no Linux', link: '/guia/instalacao' },
          { text: 'Início rápido', link: '/guia/inicio-rapido' },
        ],
      },
      {
        text: 'Usando o Winplay',
        items: [
          { text: 'Interface gráfica (Tela a tela)', link: '/guia/interface-grafica' },
          { text: 'Modos de disco e segurança', link: '/guia/discos-e-seguranca' },
          { text: 'Debloat e aplicativos', link: '/guia/debloat-e-apps' },
          { text: 'Jogos, Steam e biblioteca', link: '/guia/jogos-e-steam' },
        ],
      },
      {
        text: 'Referência',
        items: [
          { text: 'Comandos (CLI e GUI)', link: '/referencia/comandos' },
          { text: 'Arquivo winplay.yaml', link: '/referencia/configuracao' },
          { text: 'Arquitetura e segurança', link: '/referencia/arquitetura' },
          { text: 'Solução de problemas', link: '/referencia/solucao-de-problemas' },
        ],
      },
    ],

    socialLinks: [
      { icon: 'github', link: 'https://github.com/DiogoGraciano/winplay' },
    ],

    editLink: {
      pattern: 'https://github.com/DiogoGraciano/winplay/edit/main/docs/:path',
      text: 'Editar esta página no GitHub',
    },

    footer: {
      message: 'Distribuído sob a licença MIT.',
      copyright: 'Winplay — Linux → Windows em bare metal para jogos',
    },

    docFooter: {
      prev: 'Página anterior',
      next: 'Próxima página',
    },
    outline: {
      label: 'Nesta página',
      level: [2, 3],
    },
    lastUpdated: {
      text: 'Atualizado em',
    },
    returnToTopLabel: 'Voltar ao topo',
    sidebarMenuLabel: 'Menu',
    darkModeSwitchLabel: 'Tema',
    lightModeSwitchTitle: 'Mudar para tema claro',
    darkModeSwitchTitle: 'Mudar para tema escuro',
  },
})
