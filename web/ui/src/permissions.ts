/** A choice for what someone may do. The API accepts any set of permissions. */
export interface Choice {
  label: string;
  /** `own` are those of whoever chooses. */
  permissions: (own: string[]) => string[];
}

/** Few on purpose. */
export const MOST: Choice = {
  label: 'Everything except accounts',
  permissions: (own) => own.filter((name) => name !== 'accounts:write'),
};
export const READ: Choice = {
  label: 'Only look',
  permissions: (own) => own.filter((name) => name.endsWith(':read')),
};
export const ALL: Choice = { label: 'Everything, also accounts', permissions: () => ['all'] };
