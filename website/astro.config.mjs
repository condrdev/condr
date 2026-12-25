// @ts-check
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';

export default defineConfig({
  site: 'https://condr.dev',
  // The hero screenshot is imported from ../assets, outside the Vite root.
  vite: { server: { fs: { allow: ['..'] } } },
  // The docs have no landing page of their own: their roots go to Getting started.
  redirects: {
    '/docs': '/docs/start/getting-started/',
    '/zh-cn/docs': '/zh-cn/docs/start/getting-started/',
  },

  integrations: [
    starlight({
      customCss: ['./src/styles/docs.css'],
      title: { en: 'Condr Docs', 'zh-CN': 'Condr 文档' },
      favicon: '/condr.svg',
      social: [{ icon: 'github', label: 'GitHub', href: 'https://github.com/condrdev/condr' }],
      // The site title links to /docs/ (or /zh-cn/docs/), not the marketing home page.
      routeMiddleware: './src/routeData.ts',
      description: 'The workspace for coding agents. One window for every agent, local and remote. Disconnect anytime, pick up where you left off.',
      // English docs at /docs/, Chinese at /zh-cn/docs/.
      defaultLocale: 'root',
      locales: {
        root: { label: 'English', lang: 'en' },
        'zh-cn': { label: '简体中文', lang: 'zh-CN' },
      },
      sidebar: [
        {
          label: 'Introduction',
          translations: { 'zh-CN': '入门' },
          items: [
            { slug: 'docs/start/getting-started' },
            { slug: 'docs/start/install' },
            { slug: 'docs/start/concepts' },
            { slug: 'docs/start/why' },
          ],
        },
        {
          label: 'Guide',
          translations: { 'zh-CN': '使用指南' },
          items: [
            { slug: 'docs/using/overview' },
            { slug: 'docs/using/workspaces' },
            { slug: 'docs/using/worktrees' },
            { slug: 'docs/using/terminal' },
            { slug: 'docs/using/agents' },
            { slug: 'docs/using/chats' },
            { slug: 'docs/using/tasks' },
            { slug: 'docs/using/teams' },
            { slug: 'docs/using/changes' },
            { slug: 'docs/using/remote' },
            { slug: 'docs/using/mobile' },
            { slug: 'docs/using/automation' },
            { slug: 'docs/using/preferences' },
          ],
        },
        {
          label: 'Reference',
          translations: { 'zh-CN': '参考' },
          items: [{ slug: 'docs/reference/cli' }, { slug: 'docs/reference/configuration' }, { slug: 'docs/reference/keybindings' }],
        },
        {
          label: 'Help',
          translations: { 'zh-CN': '帮助' },
          items: [
            { slug: 'docs/help/troubleshooting' },
            { slug: 'docs/help/security' },
            { slug: 'docs/help/privacy' },
            { slug: 'docs/help/architecture' },
            { slug: 'docs/help/roadmap' },
          ],
        },
      ],
    }),
  ],
});
