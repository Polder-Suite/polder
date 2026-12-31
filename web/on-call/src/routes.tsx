import type { ReactNode } from 'react';
import { PeoplePage, type NavItem, type Route } from '@polder/ui';
import { DeliveryNotice } from './common';
import { AlertCount } from './Menu';
import { AlertPage } from './pages/AlertPage';
import { AlertsPage } from './pages/AlertsPage';
import { IncidentPage } from './pages/IncidentPage';
import { IncidentsPage } from './pages/IncidentsPage';
import { PoliciesPage } from './pages/PoliciesPage';
import { PolicyPage } from './pages/PolicyPage';
import { SchedulePage } from './pages/SchedulePage';
import { SchedulesPage } from './pages/SchedulesPage';

export const nav: NavItem[] = [
  { label: 'Alerts', icon: 'alert', href: '/', also: ['/alerts'], permission: 'alerts:read', extra: AlertCount },
  { label: 'Incidents', icon: 'half', href: '/incidents', permission: 'incidents:read' },
  { label: 'Schedules', icon: 'timeline', href: '/schedules', permission: 'schedules:read' },
];

export const settings: NavItem[] = [
  { label: 'Escalation', icon: 'list', href: '/policies', permission: 'policies:read' },
  { label: 'People', icon: 'people', href: '/people', permission: 'people:read' },
];

/** Every page of On-call says that nothing is sent to a phone yet. */
function withNotice(page: ReactNode) {
  return (
    <>
      <DeliveryNotice />
      {page}
    </>
  );
}

export const routes: Route[] = [
  { path: '/', render: () => withNotice(<AlertsPage />) },
  { path: '/alerts/:id', leave: '/', render: ({ id }) => withNotice(<AlertPage id={id!} />) },
  { path: '/incidents', render: () => withNotice(<IncidentsPage />) },
  { path: '/incidents/:key', leave: '/incidents', render: ({ key }) => withNotice(<IncidentPage incidentKey={key!} />) },
  { path: '/schedules', render: () => withNotice(<SchedulesPage />) },
  { path: '/schedules/:id', leave: '/schedules', render: ({ id }) => withNotice(<SchedulePage id={id!} />) },
  { path: '/policies', render: () => withNotice(<PoliciesPage />) },
  { path: '/policies/:id', leave: '/policies', render: ({ id }) => withNotice(<PolicyPage id={id!} />) },
  { path: '/people', render: () => withNotice(<PeoplePage />) },
];
