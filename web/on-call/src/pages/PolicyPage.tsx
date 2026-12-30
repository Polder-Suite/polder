import { EmptyState, PageHeader } from '@polder/ui';

export function PolicyPage({ id }: { id: string }) {
  return (
    <>
      <PageHeader title="Escalation policy">{id}</PageHeader>
      <EmptyState title="This page is not built yet" />
    </>
  );
}
