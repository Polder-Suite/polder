import { useEffect, type ReactNode } from 'react';
import { ApiError } from '../api';
import type { Data } from '../useData';
import { Button } from './Button';
import { Banner } from './display';

export function PageHeader({
  title,
  children,
  actions,
  column,
}: {
  title: string;
  /** A short description under the title. */
  children?: ReactNode;
  actions?: ReactNode;
  /**
   * Puts the page in a column in the middle, for lists and forms. `wide` is for a table with many
   * columns. Leave out for what uses the whole width, such as a board.
   */
  column?: boolean | 'wide';
}) {
  useEffect(() => {
    document.title = title;
  }, [title]);
  return (
    <div
      className={`pl-pagehead${column ? ' pl-pagehead--column' : ''}${column === 'wide' ? ' pl-pagehead--wide' : ''}`}
    >
      <div>
        <h1 className="pl-title">{title}</h1>
        {children && <p>{children}</p>}
      </div>
      {actions}
    </div>
  );
}

export function EmptyState({
  title,
  children,
  action,
}: {
  title: string;
  children?: ReactNode;
  action?: ReactNode;
}) {
  return (
    <div className="pl-state">
      <h2>{title}</h2>
      {children && <p>{children}</p>}
      {action}
    </div>
  );
}

export function LoadingState({ label = 'Loading…' }: { label?: string }) {
  return (
    <div className="pl-state" role="status">
      {label}
    </div>
  );
}

/** Shows what went wrong and how to fix it. */
export function ErrorState({ error, onRetry }: { error: unknown; onRetry?: () => void }) {
  const known = error instanceof ApiError;
  return (
    <Banner
      tone="danger"
      title={known ? `${error.title}.` : 'Something went wrong.'}
      action={
        onRetry && (
          <Button variant="secondary" onClick={onRetry}>
            Try again
          </Button>
        )
      }
    >
      {known ? error.fix : 'Reload the page.'}
    </Banner>
  );
}

/** Shows loading, error or the data from `useData`. Old data stays visible when a refresh fails. */
export function Loaded<T>({ data, children }: { data: Data<T>; children: (value: T) => ReactNode }) {
  const error = data.error !== undefined && <ErrorState error={data.error} onRetry={() => void data.refetch()} />;
  if (data.data === undefined) return error || <LoadingState />;
  return (
    <>
      {error}
      {children(data.data)}
    </>
  );
}
