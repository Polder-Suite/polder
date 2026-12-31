import { PeoplePage, type NavItem, type Route } from '@polder/ui';
import { ProjectFrame } from './Frame';
import { BacklogPage } from './pages/BacklogPage';
import { BoardPage } from './pages/BoardPage';
import { CyclesPage } from './pages/CyclesPage';
import { ItemPage } from './pages/ItemPage';
import { SettingsPage } from './pages/SettingsPage';

/** The projects and their pages are in `WorkMenu`. */
export const nav: NavItem[] = [];

export const settings: NavItem[] = [
  { label: 'Project settings', icon: 'board', href: '/settings', permission: 'projects:read' },
  { label: 'People', icon: 'people', href: '/people', permission: 'people:read' },
];

export const routes: Route[] = [
  { path: '/', render: () => <ProjectFrame>{(project) => <BoardPage project={project} />}</ProjectFrame> },
  { path: '/backlog', render: () => <ProjectFrame>{(project) => <BacklogPage project={project} />}</ProjectFrame> },
  { path: '/cycles', render: () => <ProjectFrame>{(project) => <CyclesPage project={project} />}</ProjectFrame> },
  { path: '/settings', render: () => <ProjectFrame bar={false}>{(project) => <SettingsPage project={project} />}</ProjectFrame> },
  { path: '/items/:key', leave: '/', render: ({ key }) => <ItemPage itemKey={key!} /> },
  { path: '/people', render: () => <PeoplePage /> },
];
