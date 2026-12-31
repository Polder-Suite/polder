import { useEffect } from 'react';
import { navigate, PeoplePage, type NavItem, type Route } from '@polder/ui';
import { itemHref } from './data';
import { ChangesPage } from './pages/ChangesPage';
import { ItemPage } from './pages/ItemPage';
import { ItemsPage } from './pages/ItemsPage';
import { TeamsPage } from './pages/TeamsPage';

export const nav: NavItem[] = [
  {
    label: 'All items',
    icon: 'service',
    href: '/items',
    also: ['/', '/services'],
    permission: 'services:read',
    // With a kind chosen, that entry below is the current one.
    when: (path, search) => !(path === '/items' && search.has('kind')),
  },
  { label: 'Changes', icon: 'clock', href: '/changes', permission: 'services:read' },
];

export const settings: NavItem[] = [
  { label: 'Teams', icon: 'apps', href: '/teams', permission: 'teams:read' },
  { label: 'People', icon: 'people', href: '/people', permission: 'people:read' },
];

/** An address from before, or a shorter one. What is after the question mark stays. */
function Redirect({ to, kind }: { to: string; kind?: string }) {
  useEffect(() => {
    const search = new URLSearchParams(window.location.search);
    if (kind) search.set('kind', kind);
    const query = search.toString();
    navigate(query ? `${to}?${query}` : to, { replace: true });
  }, [to, kind]);
  return null;
}

export const routes: Route[] = [
  { path: '/', render: () => <Redirect to="/items" /> },
  { path: '/items', render: () => <ItemsPage /> },
  { path: '/items/:key', leave: '/items', render: ({ key }) => <ItemPage itemKey={key!} /> },
  { path: '/services', render: () => <Redirect to="/items" kind="service" /> },
  // On-call links to it.
  { path: '/services/:key', render: ({ key }) => <Redirect to={itemHref(key!)} /> },
  { path: '/teams', render: () => <TeamsPage /> },
  { path: '/changes', render: () => <ChangesPage /> },
  { path: '/people', render: () => <PeoplePage /> },
];
