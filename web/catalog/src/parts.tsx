import { useState } from 'react';
import { Button, Checkbox, ErrorState, StatusTag, TextField, Time, Row } from '@polder/ui';
import { webAddress, type Change } from './data';

export function MissingTag() {
  return <StatusTag tone="warning">Missing</StatusTag>;
}

/** A `Row` in `Rows`. */
export function ChangeItem({ change, children }: { change: Change; children?: React.ReactNode }) {
  const href = change.url ? webAddress(change.url) : null;
  const more = Boolean(children || change.version || change.url);
  return (
    <Row
      title={change.title}
      about={
        more && (
          <span className="pl-row">
            {children}
            {change.version && <span className="pl-key">{change.version}</span>}
            {change.url &&
              (href ? (
                <a href={href} target="_blank" rel="noopener noreferrer">
                  Open link<span className="pl-hidden"> for {change.title}, in a new tab</span>
                </a>
              ) : (
                <span className="cat-wrap">{change.url}</span>
              ))}
          </span>
        )
      }
      side={
        <span className="pl-muted">
          <Time value={change.at} />
        </span>
      }
    />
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

const SHOWN = 100;

/** A searchable list of checkboxes, for picking people or items. */
export function Picker({
  legend,
  searchLabel,
  options,
  selected,
  onToggle,
}: {
  legend: string;
  searchLabel: string;
  options: { key: string; label: string }[];
  selected: (key: string) => boolean;
  onToggle: (key: string, on: boolean) => void;
}) {
  const [filter, setFilter] = useState('');
  const wanted = filter.trim().toLowerCase();
  const found = options.filter((option) => `${option.key} ${option.label}`.toLowerCase().includes(wanted));
  return (
    <fieldset className="cat-picker">
      <legend>{legend}</legend>
      <TextField
        label={searchLabel}
        type="search"
        value={filter}
        onChange={(event) => setFilter(event.target.value)}
        // Enter in a search field must not save the form.
        onKeyDown={(event) => event.key === 'Enter' && event.preventDefault()}
      />
      <div className="cat-picker__list">
        {found.slice(0, SHOWN).map((option) => (
          <Checkbox
            key={option.key}
            label={option.label}
            hint={option.label === option.key ? undefined : option.key}
            checked={selected(option.key)}
            onChange={(event) => onToggle(option.key, event.target.checked)}
          />
        ))}
        {found.length === 0 && <p className="pl-muted">Nothing matches.</p>}
        {found.length > SHOWN && (
          <p className="pl-muted">Showing the first {SHOWN}. Search to find the others.</p>
        )}
      </div>
    </fieldset>
  );
}
