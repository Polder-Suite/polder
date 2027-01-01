/** Calls to the product's own API, on the same origin. The cookie does the signing in. */
import { withBase } from './base';

export class ApiError extends Error {
  constructor(
    /** 0 when the server could not be reached. */
    readonly status: number,
    readonly code: string,
    readonly title: string,
    readonly fix: string,
    /** Seconds, from `Retry-After`. */
    readonly retryAfter?: number,
  ) {
    super(`${title}. ${fix}`);
    this.name = 'ApiError';
  }
}

export interface Page<T> {
  items: T[];
  next_cursor: string | null;
}

export interface RequestOptions {
  signal?: AbortSignal;
  /** The ETag from `getWithETag`. A 412 means someone else changed it. */
  ifMatch?: string;
  /** POST gets a new one by itself. Pass the same one to safely send the same action again. */
  idempotencyKey?: string;
}

const listeners = new Set<() => void>();

/** Runs when a call finds out that the session is over. */
export function onUnauthorized(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

const writers = new Set<() => void>();

/** Runs after the server made a change that this app asked for. */
export function onWrite(listener: () => void): () => void {
  writers.add(listener);
  return () => writers.delete(listener);
}

/** Works without HTTPS, unlike `crypto.randomUUID`. */
export function newIdempotencyKey(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('');
}

async function send<T>(
  method: string,
  path: string,
  body: unknown,
  options: RequestOptions,
): Promise<{ data: T; etag: string | null }> {
  const headers: Record<string, string> = { Accept: 'application/json' };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  if (options.ifMatch) headers['If-Match'] = options.ifMatch;
  if (method === 'POST') headers['Idempotency-Key'] = options.idempotencyKey ?? newIdempotencyKey();

  let response: Response;
  let text: string;
  try {
    response = await fetch(withBase(path), {
      method,
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
      credentials: 'same-origin',
      signal: options.signal,
    });
    text = await response.text();
  } catch (error) {
    if (options.signal?.aborted) throw error;
    throw new ApiError(0, 'unreachable', 'Cannot reach the server', 'Check your connection and try again');
  }

  let data: unknown;
  try {
    data = text ? JSON.parse(text) : undefined;
  } catch {
    data = null;
  }

  if (!response.ok) {
    const problem = (data ?? {}) as Partial<Record<'code' | 'title' | 'fix', unknown>>;
    // Asking who is signed in finds out by itself.
    if (response.status === 401 && path !== '/v1/session') {
      listeners.forEach((listener) => listener());
    }
    const read = (value: unknown, fallback: string) => (typeof value === 'string' ? value : fallback);
    throw new ApiError(
      response.status,
      read(problem.code, 'unexpected_response'),
      read(problem.title, `The server answered with ${response.status}`),
      read(problem.fix, 'Try again. If it keeps failing, check the server log.'),
      Number(response.headers.get('Retry-After')) || undefined,
    );
  }
  // Signing in and out changes nothing that a page shows.
  // Copying from Hub says itself whether there is something to load again.
  const quiet = path.startsWith('/v1/session') || path === '/v1/hub/refresh';
  if (method !== 'GET' && !quiet) writers.forEach((listener) => listener());

  if (data === null) {
    throw new ApiError(response.status, 'unexpected_response', 'The server sent an answer that cannot be read', 'Reload the page');
  }
  // A proxy that compresses the answer marks the ETag as weak (`W/`). The server
  // compares If-Match exactly, so the mark has to come off.
  const etag = response.headers.get('ETag')?.replace(/^W\//, '') ?? null;
  return { data: data as T, etag };
}

async function data<T>(method: string, path: string, body?: unknown, options: RequestOptions = {}) {
  return (await send<T>(method, path, body, options)).data;
}

export const api = {
  get: <T>(path: string, options?: RequestOptions) => data<T>('GET', path, undefined, options),
  getWithETag: <T>(path: string, options: RequestOptions = {}) => send<T>('GET', path, undefined, options),
  /** Follows `next_cursor` and returns every item. */
  async all<T>(path: string, options?: RequestOptions): Promise<T[]> {
    const items: T[] = [];
    let cursor: string | null = null;
    do {
      const next: string = cursor
        ? `${path}${path.includes('?') ? '&' : '?'}cursor=${encodeURIComponent(cursor)}`
        : path;
      const page: Page<T> = await data<Page<T>>('GET', next, undefined, options);
      items.push(...page.items);
      cursor = page.next_cursor;
    } while (cursor);
    return items;
  },
  post: <T = void>(path: string, body?: unknown, options?: RequestOptions) =>
    data<T>('POST', path, body, options),
  put: <T = void>(path: string, body: unknown, options?: RequestOptions) =>
    data<T>('PUT', path, body, options),
  patch: <T = void>(path: string, body: unknown, options?: RequestOptions) =>
    data<T>('PATCH', path, body, options),
  delete: <T = void>(path: string, options?: RequestOptions) =>
    data<T>('DELETE', path, undefined, options),
};
