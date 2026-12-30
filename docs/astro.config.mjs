import { fileURLToPath } from 'node:url'
import { defineConfig } from 'astro/config'
import starlight from '@astrojs/starlight'
import starlightLinksValidator from 'starlight-links-validator'

// The home page runs the packages of this repository, straight from their source.
const source = (name) => fileURLToPath(new URL(`../packages/${name}/src/index.ts`, import.meta.url))

export default defineConfig({
  site: 'https://creeba.com',
  base: '/',
  vite: {
    resolve: {
      alias: {
        '@streamline-pulse/creeba-core': source('core'),
        '@streamline-pulse/creeba-mesh': source('mesh'),
        '@streamline-pulse/creeba-oplog': source('oplog'),
      },
    },
  },
  integrations: [
    starlight({
      title: 'Creeba',
      plugins: [starlightLinksValidator()],
      description:
        'Each device keeps its own data and swaps its changes directly with the others. For TypeScript and Rust.',
      favicon: '/favicon.svg',
      head: [
        { tag: 'link', attrs: { rel: 'apple-touch-icon', href: '/apple-touch-icon.png' } },
        { tag: 'meta', attrs: { property: 'og:image', content: 'https://creeba.com/og.png' } },
      ],
      defaultLocale: 'root',
      locales: {
        root: { label: 'English', lang: 'en' },
        fr: { label: 'Français', lang: 'fr' },
      },
      social: [{ icon: 'github', label: 'GitHub', href: 'https://github.com/streamline-pulse/creeba' }],
      editLink: { baseUrl: 'https://github.com/streamline-pulse/creeba/edit/main/docs/' },
      expressiveCode: { defaultProps: { frame: 'none' } },
      customCss: ['./src/styles/docs.css'],
      components: {
        Footer: './src/components/Footer.astro',
        SiteTitle: './src/components/SiteTitle.astro',
      },
      sidebar: [
        { label: 'Start here', translations: { fr: 'Commencer' }, items: [{ slug: 'getting-started' }] },
        {
          label: 'Guides',
          translations: { fr: 'Guides' },
          items: [
            { slug: 'guides/core' },
            { slug: 'guides/oplog' },
            { slug: 'guides/prisma' },
            { slug: 'guides/mesh' },
            { slug: 'guides/pairing' },
            { slug: 'guides/transport' },
            { slug: 'guides/expo' },
            { slug: 'guides/rust' },
          ],
        },
        { label: 'Reference', translations: { fr: 'Référence' }, items: [{ slug: 'reference/packages' }] },
      ],
    }),
  ],
})
