import { PeoplePage, type NavItem, type Route } from '@polder/ui';
import { AnyFrame, ProjectFrame } from './Frame';
import { BacklogPage } from './pages/BacklogPage';
import { BoardPage } from './pages/BoardPage';
import { CyclesPage } from './pages/CyclesPage';
import { ItemPage } from './pages/ItemPage';
import { SettingsPage } from './pages/SettingsPage';

export const nav: NavItem[] = [
  { label: 'Board', icon: 'board', href: '/', also: ['/items'] },
  { label: 'Backlog', icon: 'list', href: '/backlog' },
  { label: 'Cycles', icon: 'clock', href: '/cycles' },
  { label: 'Settings', icon: 'settings', href: '/settings' },
  { label: 'People', icon: 'people', href: '/people' },
];

export const routes: Route[] = [
  { path: '/', render: () => <ProjectFrame>{(project) => <BoardPage project={project} />}</ProjectFrame> },
  { path: '/backlog', render: () => <ProjectFrame>{(project) => <BacklogPage project={project} />}</ProjectFrame> },
  { path: '/cycles', render: () => <ProjectFrame>{(project) => <CyclesPage project={project} />}</ProjectFrame> },
  { path: '/settings', render: () => <ProjectFrame>{(project) => <SettingsPage project={project} />}</ProjectFrame> },
  { path: '/items/:key', render: ({ key }) => <ItemPage itemKey={key!} /> },
  {
    path: '/people',
    render: () => (
      <AnyFrame>
        <PeoplePage />
      </AnyFrame>
    ),
  },
];
