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
import { HubDoor } from './pages/HubDoor';
import { INVITATION_PATH, InvitationScreen } from './pages/InvitationScreen';
import { InviteDialog } from './pages/InviteDialog';
import { ProductsPage } from './pages/ProductsPage';
import { ORGANISATIONS_PATH, OrganisationsPage } from './pages/OrganisationsPage';
import { WorkspacesPage } from './pages/WorkspacesPage';
import { SIGN_IN_PATH, SIGN_UP_PATH } from './paths';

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
  const unlinked = useData('/v1/people/without-github', (signal) =>
    api.all<{ key: string }>('/v1/people/without-github', { signal }),
  );
  const unlinkedKeys = new Set((unlinked.data ?? []).map((entry) => entry.key));
  return (
    <PeopleList
      columns={[
        {
          title: 'Sign-in',
          render: (person) => (
            <SignInTag
              person={person}
              blocked={blockedKeys.has(person.key)}
              withoutGitHub={unlinkedKeys.has(person.key)}
            />
          ),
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
          withoutGitHub={unlinkedKeys.has(person.key)}
          choices={CHOICES}
          onClose={dialog.onClose}
          onChanged={() => {
            dialog.onChanged();
            void blocked.refetch();
            void unlinked.refetch();
          }}
        />
      )}
    >
      Everyone who can sign in to Polder Hub. What someone may do in a product is set in that product.
    </PeopleList>
  );
}

function SignInTag({ person, blocked, withoutGitHub }: { person: Person; blocked: boolean; withoutGitHub: boolean }) {
  if (blocked) return <StatusTag tone="danger">Blocked</StatusTag>;
  if (withoutGitHub) {
    return <StatusTag tone="warning">{person.link_expires_at ? 'Invited' : 'No GitHub account'}</StatusTag>;
  }
  if (person.sign_in === 'active') return <StatusTag tone="success">Has an account</StatusTag>;
  if (person.sign_in === 'invited') return <StatusTag tone="warning">Invited</StatusTag>;
  return <StatusTag>No sign-in</StatusTag>;
}

export const nav: NavItem[] = [
  { label: 'Products', icon: 'list', href: '/' },
  { label: 'People', icon: 'people', href: '/people', permission: 'people:read' },
  // Products link to it.
  { label: 'Workspaces', icon: 'apps', href: '/workspaces', permission: 'accounts:write' },
];

export const routes: Route[] = [
  { path: '/', render: () => <ProductsPage /> },
  { path: '/people', render: () => <HubPeoplePage /> },
  { path: '/workspaces', render: () => <WorkspacesPage /> },
];

export const account: AccountPage[] = [
  {
    label: 'Organisations',
    path: ORGANISATIONS_PATH,
    render: () => <OrganisationsPage />,
  },
];

/** Products send people to these. */
export const gates: Route[] = [{ path: '/authorize', render: () => <AuthorizePage /> }];

/** Pages that show whoever is signed in now. */
export const entrances: Record<string, ComponentType<DoorProps>> = {
  [INVITATION_PATH]: InvitationScreen,
  [GITHUB_PATH]: GitHubPage,
  [SIGN_IN_PATH]: HubDoor,
  [SIGN_UP_PATH]: HubDoor,
};
