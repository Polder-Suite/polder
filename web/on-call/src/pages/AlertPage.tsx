import { EmptyState, PageHeader } from '@polder/ui';

export function AlertPage({ id }: { id: string }) {
  return (
    <>
      <PageHeader title="Alert">{id}</PageHeader>
      <EmptyState title="This page is not built yet" />
    </>
  );
}
