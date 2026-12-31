import { PeoplePage, type NavItem, type Route } from '@polder/ui';
import { SpaceFrame } from './Frame';
import { SuggestionCount } from './Menu';
import { EditPage } from './pages/EditPage';
import { HistoryPage } from './pages/HistoryPage';
import { HomePage } from './pages/HomePage';
import { ArchivedPage, RunbooksPage } from './pages/ListPages';
import { NewPage } from './pages/NewPage';
import { PageView } from './pages/PageView';
import { SearchPage } from './pages/SearchPage';
import { SettingsPage } from './pages/SettingsPage';
import { SuggestionsPage } from './pages/SuggestionsPage';

/** The workspaces and their pages are in `DocsMenu`. */
export const nav: NavItem[] = [
  { label: 'Search', icon: 'search', href: '/search', permission: 'pages:read' },
  { label: 'Suggestions', icon: 'check', href: '/suggestions', permission: 'pages:read', extra: SuggestionCount },
  { label: 'Runbooks', icon: 'list', href: '/runbooks', permission: 'pages:read' },
];

export const settings: NavItem[] = [
  { label: 'Workspace settings', icon: 'page', href: '/settings', permission: 'spaces:read' },
  { label: 'People', icon: 'people', href: '/people', permission: 'people:read' },
];

export const routes: Route[] = [
  { path: '/', render: () => <SpaceFrame required>{(space) => <HomePage space={space} />}</SpaceFrame> },
  { path: '/new', render: () => <SpaceFrame required>{(space) => <NewPage space={space} />}</SpaceFrame> },
  { path: '/pages/:id', render: ({ id }) => <PageView id={id!} /> },
  { path: '/pages/:id/edit', render: ({ id }) => <EditPage id={id!} /> },
  { path: '/pages/:id/history', render: ({ id }) => <HistoryPage id={id!} /> },
  {
    path: '/archived',
    render: () => (
      <SpaceFrame required>
        {(space) => <ArchivedPage space={space} />}
      </SpaceFrame>
    ),
  },
  { path: '/search', render: () => <SpaceFrame required>{(_, spaces) => <SearchPage spaces={spaces} />}</SpaceFrame> },
  {
    path: '/suggestions',
    render: () => <SpaceFrame required>{(_, spaces) => <SuggestionsPage spaces={spaces} />}</SpaceFrame>,
  },
  {
    path: '/runbooks',
    render: () => (
      <SpaceFrame>
        <RunbooksPage />
      </SpaceFrame>
    ),
  },
  { path: '/settings', render: () => <SpaceFrame required bar={false}>{(space) => <SettingsPage space={space} />}</SpaceFrame> },
  { path: '/people', render: () => <PeoplePage /> },
];
