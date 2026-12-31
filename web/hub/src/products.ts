import { api, type Page } from '@polder/ui';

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

/** Every product, and whether you may connect and remove them. */
export async function listProducts(signal: AbortSignal) {
  const items: Product[] = [];
  let canConnect = false;
  let path = '/v1/products';
  for (;;) {
    const page = await api.get<Page<Product> & { can_connect?: boolean }>(path, { signal });
    items.push(...page.items);
    canConnect = page.can_connect === true;
    if (!page.next_cursor) return { items, can_connect: canConnect };
    path = `/v1/products?cursor=${encodeURIComponent(page.next_cursor)}`;
  }
}
