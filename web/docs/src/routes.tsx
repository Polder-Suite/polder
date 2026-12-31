import type { ReactNode } from 'react';
import { PeoplePage, type NavItem, type Route } from '@polder/ui';
import { DocsFrame } from './Frame';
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

/** The tree of pages is in `DocsMenu`. */
export const nav: NavItem[] = [
  { label: 'All pages', icon: 'page', href: '/', permission: 'pages:read' },
  { label: 'Search', icon: 'search', href: '/search', permission: 'pages:read' },
  { label: 'Suggestions', icon: 'check', href: '/suggestions', permission: 'pages:read', extra: SuggestionCount },
  { label: 'Runbooks', icon: 'list', href: '/runbooks', permission: 'pages:read' },
];

export const settings: NavItem[] = [
  { label: 'Agent settings', icon: 'page', href: '/settings', permission: 'spaces:read' },
  { label: 'People', icon: 'people', href: '/people', permission: 'people:read' },
];

const framed = (page: ReactNode) => <DocsFrame>{page}</DocsFrame>;

export const routes: Route[] = [
  { path: '/', render: () => framed(<HomePage />) },
  { path: '/new', render: () => framed(<NewPage />) },
  { path: '/pages/:id', leave: '/', render: ({ id }) => <PageView id={id!} /> },
  { path: '/pages/:id/edit', leave: '/', render: ({ id }) => <EditPage id={id!} /> },
  { path: '/pages/:id/history', leave: '/', render: ({ id }) => <HistoryPage id={id!} /> },
  { path: '/archived', render: () => framed(<ArchivedPage />) },
  { path: '/search', render: () => framed(<SearchPage />) },
  { path: '/suggestions', render: () => framed(<SuggestionsPage />) },
  { path: '/runbooks', render: () => framed(<RunbooksPage />) },
  { path: '/settings', render: () => <SettingsPage /> },
  { path: '/people', render: () => <PeoplePage /> },
];
