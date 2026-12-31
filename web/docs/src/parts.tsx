import type { ReactNode } from 'react';
import { Button, ErrorState, StatusTag, useProductUrl, useWorkspaces } from '@polder/ui';
import type { Part } from './diff';
import type { Kind } from './data';

export function KindTag({ kind }: { kind: Kind }) {
  return kind === 'runbook' ? <StatusTag tone="progress">Runbook</StatusTag> : null;
}

/** The keys of services, with a link to Catalog when this installation has it. */
export function Services({ keys }: { keys: string[] }) {
  const catalog = useProductUrl('catalog');
  const { carry } = useWorkspaces();
  return (
    <span className="code dc-wrap">
      {keys.map((key, index) => (
        <span key={key}>
          {index > 0 && ', '}
          {catalog ? <a href={carry(`${catalog}/services/${encodeURIComponent(key)}`)}>{key}</a> : key}
        </span>
      ))}
    </span>
  );
}

export function LoadMore({ list }: { list: { hasMore: boolean; busy: boolean; moreError: unknown; more: () => void } }) {
  return (
    <>
      {list.moreError !== undefined && <ErrorState error={list.moreError} />}
      {list.hasMore && (
        <div>
          <Button variant="secondary" busy={list.busy} onClick={() => void list.more()}>
            Load more
          </Button>
        </div>
      )}
    </>
  );
}

export function Actions({ busy, label, onCancel, disabled, variant }: {
  busy?: boolean;
  label: string;
  onCancel: () => void;
  disabled?: boolean;
  variant?: 'primary' | 'danger';
}) {
  return (
    <div className="pl-actions">
      <Button variant="secondary" onClick={onCancel}>
        Cancel
      </Button>
      <Button type="submit" variant={variant} busy={busy} disabled={disabled}>
        {label}
      </Button>
    </div>
  );
}

export function Crumbs({ children }: { children: ReactNode[] }) {
  return (
    <nav aria-label="Breadcrumb" className="dc-crumbs">
      <ol>
        {children.filter(Boolean).map((child, index) => (
          <li key={index}>{child}</li>
        ))}
      </ol>
    </nav>
  );
}

const SIGNS = { same: ' ', add: '+', remove: '−' };
const WORDS = { same: '', add: 'Added: ', remove: 'Removed: ' };
/** Unchanged lines that are kept around a change. */
const AROUND = 3;

/** Lines that were removed and added. A sign and a word say which, not only a color. */
export function DiffView({ parts, label }: { parts: Part[]; label: string }) {
  if (parts.every((part) => part.kind === 'same')) return <p className="pl-muted">The text is the same.</p>;
  const rows: { kind: Part['kind'] | 'gap'; text: string }[] = [];
  parts.forEach((part, index) => {
    let lines = part.lines;
    let skipped = 0;
    let tail: string[] = [];
    if (part.kind === 'same') {
      const head = index === 0 ? 0 : AROUND;
      const end = index === parts.length - 1 ? 0 : AROUND;
      if (lines.length > head + end + 1) {
        skipped = lines.length - head - end;
        tail = lines.slice(lines.length - end);
        lines = lines.slice(0, head);
      }
    }
    rows.push(...lines.map((text) => ({ kind: part.kind, text })));
    if (skipped) rows.push({ kind: 'gap', text: `${skipped} unchanged lines` });
    rows.push(...tail.map((text) => ({ kind: part.kind, text })));
  });
  return (
    <div className="dc-diff code" tabIndex={0} role="group" aria-label={label}>
      {rows.map((row, index) => (
        <div key={index} className={`dc-diff__line dc-diff__line--${row.kind}`}>
          {row.kind === 'gap' ? (
            <span className="dc-diff__gap">{row.text}</span>
          ) : (
            <>
              <span aria-hidden="true" className="dc-diff__sign">
                {SIGNS[row.kind]}
              </span>
              <span className="pl-hidden">{WORDS[row.kind]}</span>
              <span>{row.text || ' '}</span>
            </>
          )}
        </div>
      ))}
    </div>
  );
}
