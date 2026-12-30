import { PeoplePage, type NavItem, type Route } from '@polder/ui';
import { ChangesPage } from './pages/ChangesPage';
import { ServicePage } from './pages/ServicePage';
import { ServicesPage } from './pages/ServicesPage';
import { TeamsPage } from './pages/TeamsPage';

export const nav: NavItem[] = [
  { label: 'Services', icon: 'service', href: '/', also: ['/services'] },
  { label: 'Teams', icon: 'apps', href: '/teams' },
  { label: 'Changes', icon: 'clock', href: '/changes' },
  { label: 'People', icon: 'people', href: '/people' },
];

export const routes: Route[] = [
  { path: '/', render: () => <ServicesPage /> },
  { path: '/services/:key', render: ({ key }) => <ServicePage serviceKey={key!} /> },
  { path: '/teams', render: () => <TeamsPage /> },
  { path: '/changes', render: () => <ChangesPage /> },
  { path: '/people', render: () => <PeoplePage /> },
];
