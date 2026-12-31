import { useSession } from './session';

/** One of the products in `GET /v1/session`. */
export interface InstalledProduct {
  /** Such as `on-call`. */
  key: string;
  name: string;
  description: string;
  /** A scheme and a host without a slash at the end. Null for the product that you are in. */
  url: string | null;
}

/** The address of another product, if this installation has it. */
export function useProductUrl(key: string): string | undefined {
  return useSession().products.find((product) => product.key === key)?.url ?? undefined;
}
