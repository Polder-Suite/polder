import { ALL, PeoplePage, type Choice, type NavItem, type Route } from '@polder/ui';
import { AuthorizePage } from './pages/AuthorizePage';
import { ConnectPage } from './pages/ConnectPage';
import { ProductsPage } from './pages/ProductsPage';

/** What someone may do in Hub itself. Each product decides what they may do there. */
const CHOICES: Choice[] = [
  { label: 'Sign in to products', permissions: () => ['products:use'] },
  { ...ALL, label: 'Also manage Hub: people and products' },
];

export const nav: NavItem[] = [
  { label: 'Products', icon: 'list', href: '/' },
  { label: 'People', icon: 'people', href: '/people', permission: 'people:read' },
];

export const routes: Route[] = [
  { path: '/', render: () => <ProductsPage /> },
  { path: '/people', render: () => <PeoplePage choices={CHOICES} /> },
];

/** Products send people to these. */
export const gates: Route[] = [
  { path: '/authorize', render: () => <AuthorizePage /> },
  { path: '/connect', render: () => <ConnectPage /> },
];
