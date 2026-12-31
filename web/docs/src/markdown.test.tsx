import { render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import { serveUnder } from '@polder/ui/testing';
import { Markdown, target } from './markdown';

const show = (text: string, sections?: Parameters<typeof Markdown>[0]['sections']) =>
  render(<Markdown text={text} base="/pages/pag_1" sections={sections} />).container;

const HOSTILE = [
  '<script>window.hacked = 1</script>',
  '<img src=x onerror="window.hacked = 1">',
  'Inline <iframe src="https://evil.example"></iframe> and <a href="javascript:alert(1)">this</a>.',
  '[one](javascript:alert(1)) [two](JaVaScRiPt:alert(1)) [three](&#106;avascript:alert(1))',
  '[four](vbscript:x) [five](data:text/html;base64,PHNjcmlwdD4=) [six](file:///etc/passwd)',
  '<javascript:alert(1)>',
  '![seven](javascript:alert(1)) ![pixel](https://evil.example/p.png)',
  '[eight](java\tscript:alert(1)) [nine](  javascript:alert(1)  )',
  '> <form action="https://evil.example"><input name=password></form>',
  '| <style>body{display:none}</style> |\n|---|\n| <svg onload=alert(1)> |',
].join('\n\n');

describe('Markdown', () => {
  it('turns hostile text into no element or link that can do harm', () => {
    const container = show(HOSTILE);
    expect(container.querySelector('script, iframe, img, form, input, style, svg, object, embed')).toBeNull();
    for (const element of container.querySelectorAll('*')) {
      for (const attribute of element.getAttributeNames()) expect(attribute).not.toMatch(/^on|^style$|^srcdoc$/);
    }
    for (const link of container.querySelectorAll('a')) {
      expect(link.getAttribute('href')).toMatch(/^(https?:|mailto:|\/)/);
    }
    // Raw HTML is shown as the text it is.
    expect(container.textContent).toContain('<script>window.hacked = 1</script>');
  });

  it('opens external links without a way back, and shows images as links', () => {
    const container = show('[out](https://example.com/a) ![A chart](https://example.com/c.png) [in](/pages/pag_2#x) [up](#roll-back)');
    const out = screen.getByRole('link', { name: 'out' });
    expect(out.getAttribute('rel')).toBe('noopener noreferrer');
    expect(screen.getByRole('link', { name: 'Image: A chart' }).getAttribute('href')).toBe('https://example.com/c.png');
    expect(screen.getByRole('link', { name: 'in' }).getAttribute('href')).toBe('/pages/pag_2#x');
    expect(screen.getByRole('link', { name: 'up' }).getAttribute('href')).toBe('/pages/pag_1#roll-back');
    expect(container.querySelector('img')).toBeNull();
  });

  it('does not take an address for one of this app when it goes elsewhere', () => {
    for (const href of ['//evil.example/x', '/\\evil.example', 'HTTP://evil.example']) {
      expect(target(href)?.kind).toBe('out');
    }
    expect(target('other.md')).toBeNull();
    expect(target('/v1/pages')?.kind).toBe('file');
  });

  it('gives the headings the anchors of the server, also for twins and marks', () => {
    const text = '# Step 1: Roll back!\n\n> ## Quoted\n\n## `deploy.sh`\n\n## Foo\n\n```\n## not this\n```\n\n## Foo\n';
    const container = show(text, [
      { heading: 'Step 1: Roll back!', level: 1, anchor: 'step-1-roll-back' },
      { heading: 'deploy.sh', level: 2, anchor: 'deploysh' },
      { heading: 'Foo', level: 2, anchor: 'foo' },
      { heading: 'Foo', level: 2, anchor: 'foo-1' },
    ]);
    expect([...container.querySelectorAll('[id]')].map((one) => one.id)).toEqual([
      's-step-1-roll-back',
      's-deploysh',
      's-foo',
      's-foo-1',
    ]);
    // The title of the page is the only first heading.
    expect(container.querySelector('h1')).toBeNull();
  });

  it('shows lists, tasks and tables', () => {
    const container = show('- [x] done\n- [ ] open\n\n| a | b |\n|:-:|--:|\n| 1 | ~~2~~ |\n');
    screen.getByRole('img', { name: 'Done' });
    screen.getByRole('img', { name: 'Not done' });
    expect(container.querySelector('td')?.className).toBe('dc-center');
    expect(container.querySelector('s')?.textContent).toBe('2');
  });
});

describe.each(['', '/docs'])('links when Docs is served under "%s"', (base) => {
  beforeEach(() => serveUnder(base));
  const href = (markdown: string) => show(markdown).querySelector('a')!.getAttribute('href');
  const here = window.location.origin;

  it('keeps links to pages in Docs, however they are written', () => {
    expect(target('/pages/pag_2#x')).toEqual({ kind: 'app', href: '/pages/pag_2#x' });
    expect(target(`${here}${base}/pages/pag_2`)).toEqual({ kind: 'app', href: '/pages/pag_2' });
    expect(href('[in](/pages/pag_2)')).toBe(`${base}/pages/pag_2`);
    expect(href(`[in](${base}/pages/pag_2)`)).toBe(`${base}/pages/pag_2`);
    expect(href('[up](#roll-back)')).toBe(`${base}/pages/pag_1#roll-back`);
  });

  it('loads another product and the API as usual', () => {
    expect(target('/work/items/A-1')).toEqual({ kind: 'file', href: '/work/items/A-1' });
    expect(target(`${base}/v1/pages/pag_1`)).toEqual({ kind: 'file', href: `${base}/v1/pages/pag_1` });
    expect(href('[item](/work/items/A-1)')).toBe('/work/items/A-1');
  });
});
