import { EmptyState, PageHeader, type NavItem, type Route } from '@polder/ui';

export const nav: NavItem[] = [{ label: 'Board', icon: 'apps', href: '/' }];

export const routes: Route[] = [
  {
    path: '/',
    render: () => (
      <>
        <PageHeader title="Board" />
        <EmptyState title="The screens are not built yet">Use the API under /v1 or MCP on /mcp.</EmptyState>
      </>
    ),
  },
];
