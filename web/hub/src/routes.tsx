import {
  ALL,
  api,
  PeopleList,
  StatusTag,
  useData,
  useSession,
  type AccountPage,
  type Choice,
  type DoorProps,
  type NavItem,
  type Person,
  type Route,
} from '@polder/ui';
import type { ComponentType } from 'react';
import { GITHUB_PATH } from './github';
import { AuthorizePage } from './pages/AuthorizePage';
import { GitHubPage } from './pages/GitHubPage';
import { InviteDialog } from './pages/InviteDialog';
import { LeaveSignUp } from './pages/LeaveSignUp';
import { PASSWORD_PATH, PasswordPage } from './pages/PasswordPage';
import { ProductsPage } from './pages/ProductsPage';
import { SET_PASSWORD_PATH, SetPasswordScreen } from './pages/SetPasswordScreen';
import { SIGN_UP_PATH } from './signUp';

/** What someone may do in Hub itself. Each product decides what they may do there. */
const CHOICES: Choice[] = [
  { label: 'Sign in to products', permissions: () => ['products:use'] },
  { ...ALL, label: 'Also manage Hub: people and accounts' },
];

interface BlockedPerson {
  key: string;
  blocked_at: string;
}

export function HubPeoplePage() {
  const { person: own } = useSession();
  const blocked = useData('/v1/people/blocked', (signal) =>
    api.all<BlockedPerson>('/v1/people/blocked', { signal }),
  );
  const blockedKeys = new Set((blocked.data ?? []).map((entry) => entry.key));
  return (
    <PeopleList
      columns={[
        {
          title: 'Sign-in',
          render: (person) => <SignInTag person={person} blocked={blockedKeys.has(person.key)} />,
        },
      ]}
      manage={(person) => {
        if (person.key === own.key) return null;
        if (blockedKeys.has(person.key)) return 'Manage sign-in';
        return person.sign_in === 'none' ? 'Invite' : 'Manage sign-in';
      }}
      dialog={(person, dialog) => (
        <InviteDialog
          person={person}
          blocked={blockedKeys.has(person.key)}
          choices={CHOICES}
          onClose={dialog.onClose}
          onChanged={() => {
            dialog.onChanged();
            void blocked.refetch();
          }}
        />
      )}
    >
      Everyone who can sign in to Polder Hub. What someone may do in a product is set in that product.
    </PeopleList>
  );
}

function SignInTag({ person, blocked }: { person: Person; blocked: boolean }) {
  if (blocked) return <StatusTag tone="danger">Blocked</StatusTag>;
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
  {
    label: 'Change password',
    path: PASSWORD_PATH,
    shown: (session) => session.has_password !== false,
    render: () => <PasswordPage />,
  },
];

/** Products send people to these. */
export const gates: Route[] = [
  { path: '/authorize', render: () => <AuthorizePage /> },
  { path: SIGN_UP_PATH, render: () => <LeaveSignUp /> },
];

/** Links that sign someone in, whoever is signed in now. */
export const entrances: Record<string, ComponentType<DoorProps>> = {
  [SET_PASSWORD_PATH]: SetPasswordScreen,
  [GITHUB_PATH]: GitHubPage,
};
