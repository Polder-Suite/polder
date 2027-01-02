import {
  api,
  StatusTag,
  TOKENS_PATH,
  useData,
  useSession,
  type AccountPage,
  type DoorProps,
  type NavItem,
  type Person,
  type Route,
} from '@polder/ui';
import type { ComponentType } from 'react';
import { RETURN_PATHS, useProvider } from './provider';
import { AuthorizePage } from './pages/AuthorizePage';
import { DELETE_ACCOUNT_PATH, DeleteAccountPage } from './pages/DeleteAccountPage';
import { ReturnPage } from './pages/ReturnPage';
import { HubDoor } from './pages/HubDoor';
import { INVITATION_PATH, InvitationScreen } from './pages/InvitationScreen';
import { InviteDialog } from './pages/InviteDialog';
import { LimitsPage } from './pages/LimitsPage';
import { PeopleList } from './pages/PeopleList';
import { ProductsPage } from './pages/ProductsPage';
import { TokensPage } from './pages/TokensPage';
import { ORGANISATIONS_PATH, OrganisationsPage } from './pages/OrganisationsPage';
import { WorkspacePage } from './pages/WorkspacePage';
import { WorkspacesPage } from './pages/WorkspacesPage';
import { SIGN_IN_PATH, SIGN_UP_PATH } from './paths';
import { ROLE_WORDS, type Role } from './roles';

interface BlockedPerson {
  key: string;
  blocked_at: string;
}

export function HubPeoplePage() {
  const { person: own } = useSession();
  const provider = useProvider()?.name ?? 'sign-in';
  const blocked = useData('/v1/people/blocked', (signal) =>
    api.all<BlockedPerson>('/v1/people/blocked', { signal }),
  );
  const blockedKeys = new Set((blocked.data ?? []).map((entry) => entry.key));
  const unlinked = useData('/v1/people/unlinked', (signal) =>
    api.all<{ key: string }>('/v1/people/unlinked', { signal }),
  );
  const unlinkedKeys = new Set((unlinked.data ?? []).map((entry) => entry.key));
  const roles = useData('/v1/people/roles', (signal) =>
    api.all<{ key: string; role: Role }>('/v1/people/roles', { signal }),
  );
  const roleOf = new Map((roles.data ?? []).map((entry) => [entry.key, entry.role]));
  return (
    <PeopleList
      columns={[
        {
          title: 'Role',
          render: (person) => {
            const role = roleOf.get(person.key);
            if (person.deleted) return <span className="pl-muted">None</span>;
            return role ? ROLE_WORDS[role] : <span className="pl-muted">None yet</span>;
          },
        },
        {
          title: 'Sign-in',
          render: (person) => (
            <SignInTag
              provider={provider}
              person={person}
              blocked={blockedKeys.has(person.key)}
              unlinked={unlinkedKeys.has(person.key)}
            />
          ),
        },
      ]}
      manage={(person) => {
        if (person.key === own.key) return roleOf.has(person.key) ? 'Change role' : null;
        if (blockedKeys.has(person.key)) return 'Manage sign-in';
        return person.sign_in === 'none' ? 'Invite' : 'Manage sign-in';
      }}
      dialog={(person, dialog) => (
        <InviteDialog
          person={person}
          role={roleOf.get(person.key)}
          self={person.key === own.key}
          blocked={blockedKeys.has(person.key)}
          unlinked={unlinkedKeys.has(person.key)}
          onClose={dialog.onClose}
          onChanged={() => {
            dialog.onChanged();
            void blocked.refetch();
            void unlinked.refetch();
            void roles.refetch();
          }}
        />
      )}
    >
      Everyone in your organisation, also people who never sign in. An admin manages people and workspaces, and can see
      and change everything. A member can use every product, and changes things in the workspaces they are a member of.
    </PeopleList>
  );
}

function SignInTag({
  person,
  blocked,
  unlinked,
  provider,
}: {
  person: Person;
  blocked: boolean;
  unlinked: boolean;
  provider: string;
}) {
  if (person.deleted) return <StatusTag>Deleted</StatusTag>;
  if (blocked) return <StatusTag tone="danger">Blocked</StatusTag>;
  if (unlinked) {
    return <StatusTag tone="warning">{person.link_expires_at ? 'Invited' : `No ${provider} account`}</StatusTag>;
  }
  if (person.sign_in === 'active') return <StatusTag tone="success">Has an account</StatusTag>;
  if (person.sign_in === 'invited') return <StatusTag tone="warning">Invited</StatusTag>;
  return <StatusTag>No sign-in</StatusTag>;
}

export const nav: NavItem[] = [
  { label: 'Products', icon: 'list', href: '/' },
  { label: 'People', icon: 'people', href: '/people', permission: 'people:read' },
  // Products link to it. Admins of a workspace manage theirs here.
  { label: 'Workspaces', icon: 'apps', href: '/workspaces' },
  { label: 'API tokens', icon: 'link', href: TOKENS_PATH },
  { label: 'Limits', icon: 'list', href: '/limits', permission: 'accounts:write' },
];

export const routes: Route[] = [
  { path: '/', render: () => <ProductsPage /> },
  { path: '/people', render: () => <HubPeoplePage /> },
  { path: '/limits', render: () => <LimitsPage /> },
  { path: '/workspaces', render: () => <WorkspacesPage /> },
  { path: TOKENS_PATH, render: () => <TokensPage /> },
  { path: '/workspaces/:key', render: ({ key }) => <WorkspacePage workspaceKey={key!} /> },
];

export const account: AccountPage[] = [
  {
    label: 'Organisations',
    path: ORGANISATIONS_PATH,
    render: () => <OrganisationsPage />,
  },
  {
    label: 'Delete account',
    path: DELETE_ACCOUNT_PATH,
    render: () => <DeleteAccountPage />,
  },
];

/** Products send people to these. */
export const gates: Route[] = [{ path: '/authorize', render: () => <AuthorizePage /> }];

/** Pages that show whoever is signed in now. */
export const entrances: Record<string, ComponentType<DoorProps>> = {
  [INVITATION_PATH]: InvitationScreen,
  ...Object.fromEntries(RETURN_PATHS.map((path) => [path, ReturnPage])),
  [SIGN_IN_PATH]: HubDoor,
  [SIGN_UP_PATH]: HubDoor,
};
