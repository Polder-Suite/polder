/**
 * Makes the documentation: every Markdown file in `docs` becomes a static page at `/docs/`.
 * The pages need no script.
 */
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import MarkdownIt from 'markdown-it';
import type { Plugin } from 'vite';

/** The menu, in this order. A page is the file `docs/<name>.md`. */
export const MENU: { title: string; pages: [name: string, title: string][] }[] = [
  {
    title: 'Start',
    pages: [
      ['index', 'Introduction'],
      ['first-steps', 'First steps'],
      ['limits', 'Limits of the beta'],
    ],
  },
  {
    title: 'Self-hosting',
    pages: [
      ['self-hosting', 'Overview'],
      ['railway', 'Railway'],
      ['docker-compose', 'Docker Compose'],
      ['helm', 'Helm'],
      ['sign-in', 'Sign-in'],
      ['settings', 'Settings'],
      ['operations', 'Backups and updates'],
    ],
  },
  {
    title: 'Products',
    pages: [
      ['hub', 'Polder Hub'],
      ['on-call', 'On-call'],
      ['catalog', 'Catalog'],
      ['work', 'Work'],
      ['docs', 'Docs'],
    ],
  },
  {
    title: 'Connect',
    pages: [
      ['api', 'API and tokens'],
      ['mcp', 'MCP for agents'],
    ],
  },
];

export const PAGES = MENU.flatMap((part) => part.pages);

/** The id of a heading, the way GitHub makes it. */
export function anchor(heading: string): string {
  return heading
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\s_-]/gu, '')
    .trim()
    .replace(/\s/g, '-');
}

/** Where a link between two Markdown files goes on the site. */
function address(href: string): string {
  const found = /^([a-z0-9-]+)\.md(#.*)?$/.exec(href);
  if (!found) return href;
  return (found[1] === 'index' ? './' : `${found[1]}.html`) + (found[2] ?? '');
}

const markdown = new MarkdownIt({ html: false });

markdown.core.ruler.push('documentation', (state) => {
  state.tokens.forEach((token, index) => {
    if (token.type === 'heading_open') token.attrSet('id', anchor(state.tokens[index + 1]?.content ?? ''));
    for (const child of token.children ?? []) {
      if (child.type === 'link_open') child.attrSet('href', address(String(child.attrGet('href') ?? '')));
    }
  });
});
// A wide table scrolls by itself, not the page.
markdown.renderer.rules.table_open = () => '<div class="wide" tabindex="0"><table>\n';
markdown.renderer.rules.table_close = () => '</table></div>\n';

const escape = (text: string) => markdown.utils.escapeHtml(text);

function menu(current: string): string {
  return MENU.map(
    (part) => `<p>${escape(part.title)}</p><ul>${part.pages
      .map(([name, title]) => {
        const here = name === current ? ' aria-current="page"' : '';
        return `<li><a href="${address(`${name}.md`)}"${here}>${escape(title)}</a></li>`;
      })
      .join('')}</ul>`,
  ).join('');
}

/** The whole page for a Markdown file. */
export function page(name: string, source: string): string {
  const title = PAGES.find(([found]) => found === name)?.[1] ?? name;
  return `<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <title>${escape(title)} | Polder Suite documentation</title>
    <link rel="icon" type="image/svg+xml" href="../../../assets/icon.svg" />
    <link rel="stylesheet" href="../src/home.css" />
    <link rel="stylesheet" href="../src/docs.css" />
  </head>
  <body>
    <header class="docs-top">
      <a href="../"><b>Polder Suite</b></a>
      <a href="./">Documentation</a>
      <a class="end" href="https://github.com/Polder-Suite/polder">GitHub</a>
    </header>
    <div class="docs">
      <nav class="side" aria-label="Documentation">${menu(name)}</nav>
      <details class="fold">
        <summary>All pages</summary>
        <nav aria-label="All pages">${menu(name)}</nav>
      </details>
      <main class="doc">
${markdown.render(source)}      </main>
    </div>
  </body>
</html>
`;
}

/** Adds the pages to the build, and serves them while developing. */
export function documentation(root: string): Plugin & { inputs: string[] } {
  const source = (name: string) => resolve(root, 'docs', `${name}.md`);
  // The pages are not files. Vite takes them for HTML because of these names.
  const inputs = PAGES.map(([name]) => resolve(root, 'docs', `${name}.html`).replaceAll('\\', '/'));
  const named = (id: string) => PAGES[inputs.indexOf(id.replaceAll('\\', '/'))]?.[0];
  return {
    name: 'polder-documentation',
    inputs,
    resolveId: (id) => (named(id) ? id : undefined),
    load(id) {
      const name = named(id);
      if (!name) return undefined;
      this.addWatchFile(source(name));
      return page(name, readFileSync(source(name), 'utf8'));
    },
    configureServer(server) {
      server.middlewares.use((request, response, next) => {
        const path = (request.url ?? '').split('?')[0] ?? '';
        if (path === '/docs') {
          response.writeHead(302, { location: '/docs/' }).end();
          return;
        }
        const name = /^\/docs\/(?:([a-z0-9-]+)\.html)?$/.exec(path);
        const found = name && PAGES.find(([each]) => each === (name[1] ?? 'index'))?.[0];
        if (!found) {
          next();
          return;
        }
        server
          .transformIndexHtml(path, page(found, readFileSync(source(found), 'utf8')))
          .then((html) => response.setHeader('content-type', 'text/html').end(html))
          .catch(next);
      });
    },
  };
}
