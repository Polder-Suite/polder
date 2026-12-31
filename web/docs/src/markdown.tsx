/**
 * Shows Markdown from anyone safely.
 *
 * markdown-it only reads the Markdown into tokens. Every element on the screen is
 * made here with React, from a fixed list: no HTML is ever inserted, raw HTML in
 * the text is shown as text, and links only go where this file allows.
 */
import MarkdownIt from 'markdown-it';
import { createElement, Fragment, memo, useMemo, type ReactNode } from 'react';
import { appPath, Icon, Link } from '@polder/ui';
import type { Section } from './data';

type Token = ReturnType<InstanceType<typeof MarkdownIt>['parse']>[number];

interface Node {
  token: Token;
  children: Node[];
}

// CommonMark with tables and strikethrough, as the server reads it for search and anchors.
const parser = new MarkdownIt('commonmark', { html: true, maxNesting: 100 }).enable(['table', 'strikethrough']);

function nest(tokens: Token[]): Node[] {
  const root: Node[] = [];
  const open: Node[][] = [root];
  for (const token of tokens) {
    if (token.nesting === -1) {
      if (open.length > 1) open.pop();
      continue;
    }
    const node: Node = { token, children: token.type === 'inline' || token.type === 'image' ? nest(token.children ?? []) : [] };
    open[open.length - 1]!.push(node);
    if (token.nesting === 1) open.push(node.children);
  }
  return root;
}

/** The text of a heading or an image, without Markdown marks. */
function textOf(nodes: Node[]): string {
  return nodes
    .map(({ token, children }) => {
      if (token.type === 'text' || token.type === 'code_inline') return token.content;
      if (token.type === 'softbreak' || token.type === 'hardbreak') return ' ';
      return textOf(children);
    })
    .join('');
}

const oneLine = (text: string) => text.split(/\s+/).filter(Boolean).join(' ');

export type Target = { kind: 'app' | 'file' | 'out'; href: string } | { kind: 'anchor'; anchor: string };

/** Where a link may go. Nothing means that it is shown as text. */
export function target(href: string): Target | null {
  const trimmed = href.trim();
  if (trimmed.startsWith('#')) return { kind: 'anchor', anchor: trimmed.slice(1) };
  let url: URL;
  try {
    url = new URL(trimmed, window.location.origin);
  } catch {
    return null;
  }
  if (url.protocol === 'mailto:') return { kind: 'out', href: url.href };
  if (url.protocol !== 'http:' && url.protocol !== 'https:') return null;
  const absolute = /^[a-z][a-z0-9+.-]*:/i.test(trimmed);
  if (url.origin !== window.location.origin) return { kind: 'out', href: url.href };
  // Without a scheme, only a path from the root has a meaning.
  if (!absolute && !trimmed.startsWith('/')) return null;
  const path = `${url.pathname}${url.search}${url.hash}`;
  // The API gives the link to a page without the path of Docs, so that is how people write it.
  if (!absolute && url.pathname.startsWith('/pages/')) return { kind: 'app', href: path };
  const inApp = appPath(path);
  // Another program on this server, such as Work beside Docs, or the API and MCP, which are not screens.
  if (inApp === null || /^\/(v1|mcp|health)([/?#]|$)/.test(inApp)) return { kind: 'file', href: path };
  return { kind: 'app', href: inApp };
}

interface Options {
  /** The path of the page, for links to a heading on it. */
  base: string;
  /** The headings as the server names them. Without them headings have no link. */
  sections?: Section[];
  onHeading?: (anchor: string) => void;
}

function link(href: string, key: number, children: ReactNode, options: Options, title?: string): ReactNode {
  const to = target(href);
  if (!to) return <Fragment key={key}>{children}</Fragment>;
  if (to.kind === 'anchor') {
    return (
      <Link key={key} href={`${options.base}#${to.anchor}`} title={title} onClick={() => options.onHeading?.(safeDecode(to.anchor))}>
        {children}
      </Link>
    );
  }
  if (to.kind === 'app') {
    return (
      <Link key={key} href={to.href} title={title}>
        {children}
      </Link>
    );
  }
  return (
    <a key={key} href={to.href} title={title} rel="noopener noreferrer">
      {children}
    </a>
  );
}

function safeDecode(text: string) {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}

const SIMPLE: Record<string, string> = {
  blockquote_open: 'blockquote',
  bullet_list_open: 'ul',
  em_open: 'em',
  strong_open: 'strong',
  s_open: 's',
  thead_open: 'thead',
  tbody_open: 'tbody',
  tr_open: 'tr',
};

const isComment = (html: string) => /^\s*<!--([\s\S]*?)-->\s*$/.test(html);

function render(nodes: Node[], options: Options, anchors: Map<Node, string>, inLink = false): ReactNode[] {
  return nodes.map((node, key) => {
    const { token, children } = node;
    const inner = () => render(children, options, anchors, inLink);
    switch (token.type) {
      case 'inline':
        return <Fragment key={key}>{inner()}</Fragment>;
      case 'text':
        return token.content;
      case 'softbreak':
        return '\n';
      case 'hardbreak':
        return <br key={key} />;
      case 'hr':
        return <hr key={key} />;
      case 'code_inline':
        return <code key={key}>{token.content}</code>;
      case 'fence':
      case 'code_block':
        return (
          // Focusable, so that a long line can be scrolled with the keyboard.
          <pre key={key} tabIndex={0}>
            <code>{token.content}</code>
          </pre>
        );
      case 'html_block':
        return isComment(token.content) ? null : (
          <pre key={key} tabIndex={0}>
            <code>{token.content}</code>
          </pre>
        );
      case 'html_inline':
        return isComment(token.content) ? null : token.content;
      case 'paragraph_open':
        // In a list without empty lines a paragraph is only its text.
        return token.hidden ? <Fragment key={key}>{inner()}</Fragment> : <p key={key}>{inner()}</p>;
      case 'heading_open': {
        // The title of the page is the only heading of the first level.
        const level = Math.min(Number(token.tag.slice(1)) + 1, 6);
        const anchor = anchors.get(node);
        if (anchor === undefined) return createElement(`h${level}`, { key }, inner());
        const text = oneLine(textOf(children));
        return (
          <div key={key} className="dc-heading">
            {createElement(`h${level}`, { id: `s-${anchor}`, tabIndex: -1 }, inner())}
            <button type="button" className="dc-heading__link" onClick={() => options.onHeading?.(anchor)}>
              <Icon name="link" size={16} />
              <span className="pl-hidden">Copy link to {text}</span>
            </button>
          </div>
        );
      }
      case 'ordered_list_open': {
        const start = token.attrGet('start');
        return (
          <ol key={key} start={start === null ? undefined : Number(start)}>
            {inner()}
          </ol>
        );
      }
      case 'list_item_open':
        return <ListItem key={key} node={node} content={inner()} options={options} anchors={anchors} />;
      case 'table_open':
        return (
          <div key={key} className="pl-scroll" tabIndex={0} role="group" aria-label="Table">
            <table className="pl-table">{inner()}</table>
          </div>
        );
      case 'th_open':
      case 'td_open': {
        const align = /text-align:\s*(center|right)/.exec(String(token.attrGet('style') ?? ''))?.[1];
        return createElement(token.tag, { key, className: align && `dc-${align}` }, inner());
      }
      case 'link_open': {
        const content = render(children, options, anchors, true);
        return link(String(token.attrGet('href') ?? ''), key, content, options, token.attrGet('title')?.toString());
      }
      case 'image': {
        // Never loaded: it is a link to the image, so that no page can make a reader fetch anything.
        const alt = textOf(children) || 'Image';
        if (inLink) return alt;
        return link(String(token.attrGet('src') ?? ''), key, `Image: ${alt}`, options);
      }
      default: {
        const tag = SIMPLE[token.type];
        return tag ? createElement(tag, { key }, inner()) : <Fragment key={key}>{token.content || inner()}</Fragment>;
      }
    }
  });
}

/** A list item. `[ ]` and `[x]` at its start are shown as a box. */
function ListItem({ node, content, options, anchors }: { node: Node; content: ReactNode; options: Options; anchors: Map<Node, string> }) {
  const paragraph = node.children[0];
  const inline = paragraph?.token.type === 'paragraph_open' ? paragraph.children[0] : undefined;
  const first = inline?.children[0];
  const box = first?.token.type === 'text' ? /^\[([ xX])\](\s|$)/.exec(first.token.content) : null;
  if (!box || !paragraph || !inline || !first) return <li>{content}</li>;
  const done = box[1] !== ' ';
  const rest: Node = {
    ...first,
    token: { ...first.token, content: first.token.content.slice(box[0].length) } as Token,
  };
  const trimmed: Node = { ...inline, children: [rest, ...inline.children.slice(1)] };
  const children: Node[] = [{ ...paragraph, children: [trimmed] }, ...node.children.slice(1)];
  return (
    <li className="dc-task">
      <span role="img" aria-label={done ? 'Done' : 'Not done'} className="dc-task__box">
        {done ? '☑' : '☐'}
      </span>{' '}
      {render(children, options, anchors)}
    </li>
  );
}

/** Gives the headings at the top of the text the anchors of the server, in order. */
function anchorsFor(nodes: Node[], sections: Section[] | undefined): Map<Node, string> {
  const anchors = new Map<Node, string>();
  if (!sections) return anchors;
  let next = 0;
  for (const node of nodes) {
    if (node.token.type !== 'heading_open') continue;
    const level = Number(node.token.tag.slice(1));
    const text = oneLine(textOf(node.children));
    const found = sections.findIndex((one, index) => index >= next && one.level === level && oneLine(one.heading) === text);
    // Should the two readings differ on the text, the place in the order still counts.
    const index = found >= 0 ? found : sections[next]?.level === level ? next : -1;
    if (index < 0) continue;
    anchors.set(node, sections[index]!.anchor);
    next = index + 1;
  }
  return anchors;
}

export const Markdown = memo(function Markdown({ text, base, sections, onHeading }: { text: string } & Options) {
  const nodes = useMemo(() => nest(parser.parse(text, {})), [text]);
  const anchors = anchorsFor(nodes, sections);
  return <div className="dc-markdown reading">{render(nodes, { base, sections, onHeading }, anchors)}</div>;
});
