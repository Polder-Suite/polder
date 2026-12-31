import type { ReactNode } from 'react';
import { Banner, Button, ErrorState } from '@polder/ui';
import { PRIORITY_WORDS, type Priority } from './data';

export function PriorityLabel({ priority }: { priority: Priority }) {
  return (
    <span className={`wk-prio wk-prio--${priority}`}>
      {PRIORITY_WORDS[priority]}
      <span className="pl-hidden"> priority</span>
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

/** Someone else changed a field that is also being changed here. */
export function Conflict({ field, theirs, onTheirs, onMine }: {
  field: string;
  theirs: ReactNode;
  onTheirs: () => void;
  onMine: () => void;
}) {
  return (
    <Banner tone="warning" title={`Someone else changed the ${field}.`}>
      <p>It is now saved as:</p>
      <blockquote className="wk-theirs">{theirs}</blockquote>
      <div className="pl-row">
        <Button variant="secondary" onClick={onTheirs}>
          Use theirs<span className="pl-hidden"> for the {field}</span>
        </Button>
        <Button variant="secondary" onClick={onMine}>
          Keep mine<span className="pl-hidden"> for the {field}</span>
        </Button>
      </div>
    </Banner>
  );
}
