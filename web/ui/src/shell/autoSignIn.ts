/**
 * Whether a product may start signing in by itself. It does so at most once in a while, so
 * that nothing can send someone round in circles: not a sign-in that is refused or fails,
 * not a cookie that does not stick, and not the back button.
 */
import { basePath } from '../base';

/** Signing in that works takes a second or so, a loop comes back at once. */
const PAUSE = 30_000;
/** Someone signed out, and Hub may still know them. Only a click signs them in again. */
const SIGNED_OUT = 'signed-out';

/** Per tab and per product, also when the products share an address. */
const key = () => `polder.sign-in${basePath()}`;

export function mayStart(): boolean {
  try {
    const last = window.sessionStorage.getItem(key());
    return last !== SIGNED_OUT && !(Date.now() - Number(last) < PAUSE);
  } catch {
    return false;
  }
}

/** False when it cannot be kept, and then nothing may start by itself. */
function keep(value: string): boolean {
  try {
    window.sessionStorage.setItem(key(), value);
    return true;
  } catch {
    return false;
  }
}

export const started = () => keep(String(Date.now()));
export const signedOut = () => keep(SIGNED_OUT);

export function forget() {
  try {
    window.sessionStorage.removeItem(key());
  } catch {
    // Then nothing was kept either.
  }
}
