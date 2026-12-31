/** The role of a person in the organisation. */
export type Role = 'admin' | 'member';

export const ROLE_WORDS: Record<Role, string> = { admin: 'Admin', member: 'Member' };

export const ROLE_MEANS: Record<Role, string> = {
  admin: 'An admin manages people and workspaces, and can see and change everything, private workspaces too.',
  member: 'A member can use every product, and changes things in the workspaces they are a member of.',
};

export const ROLE_OPTIONS = (['member', 'admin'] as const).map((value) => ({ value, label: ROLE_WORDS[value] }));
