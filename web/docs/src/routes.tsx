import type { ReactNode } from 'react';
import { type NavItem, type Route } from '@polder/ui';
import { DocsFrame } from './Frame';
import { CollectionsPage } from './pages/CollectionsPage';
import { EditPage } from './pages/EditPage';
import { HistoryPage } from './pages/HistoryPage';
import { HomePage } from './pages/HomePage';
import { ArchivedPage, RunbooksPage } from './pages/ListPages';
import { NewPage } from './pages/NewPage';
import { PageView } from './pages/PageView';
import { SearchPage } from './pages/SearchPage';
import { SettingsPage } from './pages/SettingsPage';
import { SuggestionsPage } from './pages/SuggestionsPage';

/** All of the menu is in `DocsMenu`, so that the pages of a collection come first. */
export const nav: NavItem[] = [];

export const settings: NavItem[] = [
  { label: 'Agent settings', icon: 'page', href: '/settings', permission: 'spaces:read' },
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
  { path: '/collections', render: () => framed(<CollectionsPage />) },
  { path: '/settings', render: () => <SettingsPage /> },
];
