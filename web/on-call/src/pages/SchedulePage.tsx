import { EmptyState, PageHeader } from '@polder/ui';

export function SchedulePage({ id }: { id: string }) {
  return (
    <>
      <PageHeader title="Schedule">{id}</PageHeader>
      <EmptyState title="This page is not built yet" />
    </>
  );
}
