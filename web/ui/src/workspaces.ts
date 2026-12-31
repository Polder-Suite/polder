/**
 * The workspaces of the organisation, and the one you are in. You are always in exactly
 * one. With only one there is nothing to switch to, and no screen shows anything about
 * workspaces.
 */
import { createContext, useContext, useLayoutEffect } from 'react';

/** One item of `GET /v1/workspaces`. */
export interface Workspace {
  key: string;
  name: string;
  archived: boolean;
  /** Only its members and organisation admins see that it exists. */
  private?: boolean;
  /** Whether you may change what is in it. */
  can_change?: boolean;
}

export interface Workspaces {
  /** Every workspace, also the archived ones. */
  all: Workspace[];
  /** Those that are not archived. */
  open: Workspace[];
  /** Open ones where you may change things. A thing can be moved to one of these. */
  writable: Workspace[];
  /** Whether something new can be made in the current workspace. */
  canMake: boolean;
  /** Whether you may change what is in this one. What is in none is for everybody. */
  canChange: (key: string | null | undefined) => boolean;
  /** There is something to switch to: more than one, or an archived one. */
  many: boolean;
  /**
   * The key of the one you are in, which new things are made in. Null when there is
   * none that you can see, and until the list is there.
   */
  current: string | null;
  /** The name, or the key when the workspace is not known. */
  name: (key: string) => string;
  choose: (key: string) => void;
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
  writable: [],
  canMake: true,
  canChange: () => true,
  many: false,
  current: null,
  name: (key) => key,
  choose: () => {},
  carry: (url) => url,
  loading: false,
  error: undefined,
  retry: () => {},
};

export const WorkspacesContext = createContext<Workspaces>(NO_WORKSPACES);

export const useWorkspaces = () => useContext(WorkspacesContext);

/** Hands the choice to a product on another address. */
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

/** `path` with the filter for a workspace. */
export function inWorkspace(path: string, workspace: string | null): string {
  if (workspace === null) return path;
  return `${path}${path.includes('?') ? '&' : '?'}workspace=${encodeURIComponent(workspace)}`;
}

/**
 * For the page of one thing: when it is in another workspace than the one you are in,
 * you go there. Once per thing, so that it never fights the person.
 */
export function useOpenedWorkspace(thing: string, workspace: string | null | undefined) {
  const { current, choose, all } = useWorkspaces();
  useLayoutEffect(() => {
    if (current === null || !workspace || current === workspace) return;
    if (all.some((one) => one.key === workspace)) choose(workspace);
  }, [thing, workspace]);
}
