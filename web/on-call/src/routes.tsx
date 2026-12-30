import type { ReactNode } from 'react';
import { PeoplePage, type NavItem, type Route } from '@polder/ui';
import { DeliveryNotice } from './common';
import { AlertPage } from './pages/AlertPage';
import { AlertsPage } from './pages/AlertsPage';
import { IncidentPage } from './pages/IncidentPage';
import { IncidentsPage } from './pages/IncidentsPage';
import { PoliciesPage } from './pages/PoliciesPage';
import { PolicyPage } from './pages/PolicyPage';
import { SchedulePage } from './pages/SchedulePage';
import { SchedulesPage } from './pages/SchedulesPage';

export const nav: NavItem[] = [
  { label: 'Alerts', icon: 'alert', href: '/', also: ['/alerts'] },
  { label: 'Incidents', icon: 'half', href: '/incidents' },
  { label: 'Schedules', icon: 'timeline', href: '/schedules' },
  { label: 'Escalation', icon: 'list', href: '/policies' },
  { label: 'People', icon: 'people', href: '/people' },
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
  { path: '/alerts/:id', render: ({ id }) => withNotice(<AlertPage id={id!} />) },
  { path: '/incidents', render: () => withNotice(<IncidentsPage />) },
  { path: '/incidents/:key', render: ({ key }) => withNotice(<IncidentPage incidentKey={key!} />) },
  { path: '/schedules', render: () => withNotice(<SchedulesPage />) },
  { path: '/schedules/:id', render: ({ id }) => withNotice(<SchedulePage id={id!} />) },
  { path: '/policies', render: () => withNotice(<PoliciesPage />) },
  { path: '/policies/:id', render: ({ id }) => withNotice(<PolicyPage id={id!} />) },
  { path: '/people', render: () => withNotice(<PeoplePage />) },
];
