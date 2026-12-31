/** One item of `GET /v1/products`. */
export interface Product {
  id: string;
  name: string;
  /** A scheme and a host without a slash at the end. */
  address: string;
  /** When you last signed in there. */
  last_sign_in_at: string | null;
  /** These are only for administrators. */
  approved_by: string | null;
  approved_at: string | null;
  last_contact_at: string | null;
}
