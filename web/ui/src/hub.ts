/** Signing in with Polder Hub, for the screens of a product. */
import { ApiError } from './api';

export const HUB = 'Polder Hub';
export const SIGN_IN_SETTINGS_PATH = '/sign-in-settings';
/** Hub sends people back to this page. */
export const SIGNED_IN_PATH = '/signed-in';

/** The Hub that this product is connected to. */
export interface HubLink {
  name: string;
  /** A scheme and a host without a slash at the end. */
  address: string;
}

/** An answer that says where the browser must go next. */
export interface Redirect {
  redirect: string;
}

/** Leaves this app. An object, so that a test can replace it. */
export const browser = {
  go(url: string) {
    window.location.assign(url);
  },
};

/** Whether someone must first agree with an address that is not encrypted. */
export function isNotEncrypted(error: unknown): boolean {
  return error instanceof ApiError && error.code === 'not_encrypted';
}
