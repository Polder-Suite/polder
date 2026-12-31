import {
  ALL,
  PeopleList,
  StatusTag,
  useSession,
  type AccountPage,
  type Choice,
  type DoorProps,
  type NavItem,
  type Person,
  type Route,
} from '@polder/ui';
import type { ComponentType } from 'react';
import { AuthorizePage } from './pages/AuthorizePage';
import { ConnectPage } from './pages/ConnectPage';
import { InviteDialog } from './pages/InviteDialog';
import { PASSWORD_PATH, PasswordPage } from './pages/PasswordPage';
import { ProductsPage } from './pages/ProductsPage';
import { SET_PASSWORD_PATH, SetPasswordScreen } from './pages/SetPasswordScreen';

/** What someone may do in Hub itself. Each product decides what they may do there. */
const CHOICES: Choice[] = [
  { label: 'Sign in to products', permissions: () => ['products:use'] },
  { ...ALL, label: 'Also manage Hub: people and products' },
];

export function HubPeoplePage() {
  const { person: own } = useSession();
  return (
    <PeopleList
      columns={[{ title: 'Sign-in', render: (person) => <SignInTag person={person} /> }]}
      manage={(person) =>
        person.key === own.key ? null : person.sign_in === 'none' ? 'Invite' : 'Manage sign-in'
      }
      dialog={(person, dialog) => <InviteDialog person={person} choices={CHOICES} {...dialog} />}
    >
      Everyone who can sign in to Polder Hub. What someone may do in a product is set in that product.
    </PeopleList>
  );
}

function SignInTag({ person }: { person: Person }) {
  if (person.sign_in === 'active') return <StatusTag tone="success">Can sign in</StatusTag>;
  if (person.sign_in === 'invited') return <StatusTag tone="warning">Invited</StatusTag>;
  return <StatusTag>No sign-in</StatusTag>;
}

export const nav: NavItem[] = [
  { label: 'Products', icon: 'list', href: '/' },
  { label: 'People', icon: 'people', href: '/people', permission: 'people:read' },
];

export const routes: Route[] = [
  { path: '/', render: () => <ProductsPage /> },
  { path: '/people', render: () => <HubPeoplePage /> },
];

export const account: AccountPage[] = [
  { label: 'Change password', path: PASSWORD_PATH, render: () => <PasswordPage /> },
];

/** Products send people to these. */
export const gates: Route[] = [
  { path: '/authorize', render: () => <AuthorizePage /> },
  { path: '/connect', render: () => <ConnectPage /> },
];

/** Links that sign someone in, whoever is signed in now. */
export const entrances: Record<string, ComponentType<DoorProps>> = {
  [SET_PASSWORD_PATH]: SetPasswordScreen,
};
