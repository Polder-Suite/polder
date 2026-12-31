/** Signing in with Polder Hub, for the screens of a product. */
import { ApiError } from './api';
import type { Session } from './session';

export const HUB = 'Polder Hub';
export const SIGN_IN_SETTINGS_PATH = '/sign-in-settings';
/** Hub sends people back to this page. */
export const SIGNED_IN_PATH = '/signed-in';
/** The command `sign-in` prints a link to this page, for when Hub is lost. */
export const SIGN_IN_LINK_PATH = '/sign-in-link';

/** Hub opens a product with this after the address, so that signing in starts by itself. */
export const SIGN_IN_HASH = '#sign-in';

export function removeSignInHash() {
  window.history.replaceState(null, '', window.location.pathname + window.location.search);
}

/** Where Hub is. */
export interface HubLink {
  name: string;
  /** A scheme and a host without a slash at the end. */
  address: string;
}

/** An answer that says where the browser must go next. */
export interface Redirect {
  redirect: string;
}

/** Someone is in, and goes on to the page they wanted. */
export interface SignedIn {
  session: Session;
  return_to: string;
}

export function isNotEncrypted(error: unknown): boolean {
  return error instanceof ApiError && error.code === 'not_encrypted';
}

/** Leaves this app. An object, so that a test can replace it. */
export const browser = {
  go(url: string) {
    window.location.assign(url);
  },
};
