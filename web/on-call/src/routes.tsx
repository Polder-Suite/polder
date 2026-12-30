import { PeoplePage, type NavItem, type Route } from '@polder/ui';
import { AlertPage } from './pages/AlertPage';
import { AlertsPage } from './pages/AlertsPage';
import { PoliciesPage } from './pages/PoliciesPage';
import { PolicyPage } from './pages/PolicyPage';
import { SchedulePage } from './pages/SchedulePage';
import { SchedulesPage } from './pages/SchedulesPage';

export const nav: NavItem[] = [
  { label: 'Alerts', icon: 'alert', href: '/', also: ['/alerts'] },
  { label: 'Schedules', icon: 'timeline', href: '/schedules' },
  { label: 'Escalation', icon: 'list', href: '/policies' },
  { label: 'People', icon: 'people', href: '/people' },
];

export const routes: Route[] = [
  { path: '/', render: () => <AlertsPage /> },
  { path: '/alerts/:id', render: ({ id }) => <AlertPage id={id!} /> },
  { path: '/schedules', render: () => <SchedulesPage /> },
  { path: '/schedules/:id', render: ({ id }) => <SchedulePage id={id!} /> },
  { path: '/policies', render: () => <PoliciesPage /> },
  { path: '/policies/:id', render: ({ id }) => <PolicyPage id={id!} /> },
  { path: '/people', render: () => <PeoplePage /> },
];
