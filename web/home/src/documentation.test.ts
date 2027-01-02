import { expect, test } from 'vitest';
import { anchor, PAGES, page } from '../documentation';

const sources = Object.fromEntries(
  Object.entries(import.meta.glob<string>('../docs/*.md', { query: '?raw', import: 'default', eager: true })).map(
    ([path, source]) => [path.replace(/^.*\/|\.md$/g, ''), source],
  ),
);
const render = (name: string) => new DOMParser().parseFromString(page(name, sources[name] ?? ''), 'text/html');

test('the menu has every page, and every page in the menu has a file', () => {
  expect(PAGES.map(([name]) => name).sort()).toEqual(Object.keys(sources).sort());
});

test('every link between pages goes to a page and a heading that exist', () => {
  for (const [name] of PAGES) {
    for (const link of render(name).querySelectorAll('.doc a[href]')) {
      const href = link.getAttribute('href') ?? '';
      if (/^https?:/.test(href)) continue;
      const found = /^(\.\/|[a-z0-9-]+\.html)?(?:#(.+))?$/.exec(href);
      expect(found, `${name}: ${href}`).not.toBeNull();
      const file = found?.[1];
      const to = !file ? name : file === './' ? 'index' : file.replace('.html', '');
      expect(sources[to], `${name}: ${href}`).toBeDefined();
      if (found?.[2]) expect(render(to).getElementById(found[2]), `${name}: ${href}`).not.toBeNull();
    }
  }
});

test('every page has one title, marks itself in the menu and uses no long dash', () => {
  for (const [name] of PAGES) {
    const document = render(name);
    expect(document.querySelectorAll('h1').length, name).toBe(1);
    expect(document.querySelectorAll('.side [aria-current="page"]').length, name).toBe(1);
    expect(sources[name], name).not.toContain('\u2014');
  }
});

test('HTML in a page is shown as text', () => {
  expect(page('index', '<script>alert(1)</script>')).not.toContain('<script>');
});

test('a heading gets the id that GitHub would give it', () => {
  expect(anchor('3. Invite your team')).toBe('3-invite-your-team');
});
