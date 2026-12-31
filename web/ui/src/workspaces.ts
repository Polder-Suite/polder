/**
 * The workspaces of the organisation, and which one is chosen. With only one that is not
 * archived there is nothing to choose, and no screen shows anything about workspaces.
 */
import { createContext, useContext, useLayoutEffect } from 'react';

/** One item of `GET /v1/workspaces`. */
export interface Workspace {
  key: string;
  name: string;
  archived: boolean;
}

export interface Workspaces {
  /** Every workspace, also the archived ones. */
  all: Workspace[];
  /** Those that are not archived. */
  open: Workspace[];
  /** More than one is not archived, so there is something to choose. */
  many: boolean;
  /** The key of the chosen one, or null for all of them. Always null without `many`. */
  chosen: string | null;
  /** The name, or the key when the workspace is not known. */
  name: (key: string) => string;
  choose: (key: string | null) => void;
  /** Adds the choice to the address of another product. */
  carry: (url: string) => string;
  loading: boolean;
  /** The list could not be loaded, so everything is shown. */
  error: unknown;
  retry: () => void;
}

export const NO_WORKSPACES: Workspaces = {
  all: [],
  open: [],
  many: false,
  chosen: null,
  name: (key) => key,
  choose: () => {},
  carry: (url) => url,
  loading: false,
  error: undefined,
  retry: () => {},
};

export const WorkspacesContext = createContext<Workspaces>(NO_WORKSPACES);

export const useWorkspaces = () => useContext(WorkspacesContext);

/** Hands the choice to a product on another address. Empty stands for all workspaces. */
export const CARRIED = 'polder_workspace';
const PENDING = 'polder.workspace.carried';
const FORWARD = 'polder.workspace.forward';
const storedKey = (organisation: string) => `polder.workspace.${organisation}`;

function read(storage: 'localStorage' | 'sessionStorage', key: string): string | null {
  try {
    return window[storage].getItem(key);
  } catch {
    return null;
  }
}

function write(storage: 'localStorage' | 'sessionStorage', key: string, value: string | null) {
  try {
    if (value === null) window[storage].removeItem(key);
    else window[storage].setItem(key, value);
  } catch {
    // Without storage the choice lasts until the page is left.
  }
}

/**
 * Takes a choice that came along in the address, and removes it from the address. It
 * waits in the tab until it is known who is signed in, also while signing in.
 */
export function takeCarried() {
  const url = new URL(window.location.href);
  const carried = url.searchParams.get(CARRIED);
  if (carried === null) return;
  write('sessionStorage', PENDING, carried);
  url.searchParams.delete(CARRIED);
  window.history.replaceState(window.history.state, '', url.pathname + url.search + url.hash);
}

/** The choice for this organisation, after what came along in the address. */
export function readChoice(organisation: string): string {
  const carried = read('sessionStorage', PENDING);
  if (carried !== null) {
    write('localStorage', storedKey(organisation), carried);
    write('sessionStorage', PENDING, null);
    return carried;
  }
  return read('localStorage', storedKey(organisation)) ?? '';
}

export function writeChoice(organisation: string, choice: string) {
  write('localStorage', storedKey(organisation), choice);
}

/**
 * Hub has no choice of its own. It only passes on what came along, so that switching
 * from one product to another through Hub keeps it.
 */
export function forwarded(): string | null {
  const carried = read('sessionStorage', PENDING);
  if (carried !== null) {
    write('sessionStorage', FORWARD, carried);
    write('sessionStorage', PENDING, null);
  }
  return read('sessionStorage', FORWARD);
}

/** `url` with the choice after it. Only for addresses of products. */
export function addChoice(url: string, choice: string): string {
  const hash = url.indexOf('#');
  const before = hash < 0 ? url : url.slice(0, hash);
  const join = before.includes('?') ? '&' : '?';
  return `${before}${join}${CARRIED}=${encodeURIComponent(choice)}${url.slice(before.length)}`;
}

/** `path` with the filter for the chosen workspace. */
export function inWorkspace(path: string, chosen: string | null): string {
  if (chosen === null) return path;
  return `${path}${path.includes('?') ? '&' : '?'}workspace=${encodeURIComponent(chosen)}`;
}

/**
 * The name to show next to a thing in a list: only when there is more than one workspace
 * and all of them are shown.
 */
export function useWorkspaceLabel() {
  const { many, chosen, name } = useWorkspaces();
  return (key: string | null | undefined) => (many && chosen === null && key ? name(key) : undefined);
}

/**
 * For the page of one thing: when another workspace is chosen than the one it is in,
 * that one gets chosen. Once per thing, so that it never fights the person. "All
 * workspaces" stays, and an archived workspace cannot be chosen.
 */
export function useOpenedWorkspace(thing: string, workspace: string | null | undefined) {
  const { chosen, choose, open } = useWorkspaces();
  useLayoutEffect(() => {
    if (chosen === null || !workspace || chosen === workspace) return;
    if (open.some((one) => one.key === workspace)) choose(workspace);
  }, [thing, workspace]);
}
