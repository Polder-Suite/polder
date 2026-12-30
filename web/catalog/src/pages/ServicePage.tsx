import { EmptyState, PageHeader } from '@polder/ui';

export function ServicePage({ serviceKey }: { serviceKey: string }) {
  return (
    <>
      <PageHeader title="Service">{serviceKey}</PageHeader>
      <EmptyState title="This page is not built yet" />
    </>
  );
}
