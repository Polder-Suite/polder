import { describe, expect, it, vi } from 'vitest';
import { api, ApiError, onUnauthorized } from './api';
import { mockApi } from './testing';

const problem = { status: 409, code: 'no_one_on_call', title: 'Nobody is on call', fix: 'Add a shift' };

describe('api', () => {
  it('turns problem JSON into an ApiError', async () => {
    mockApi({ 'GET /v1/on-call': { status: 409, body: problem } });
    const error = await api.get('/v1/on-call').catch((caught: unknown) => caught);
    expect(error).toBeInstanceOf(ApiError);
    expect(error).toMatchObject({ status: 409, code: 'no_one_on_call', title: 'Nobody is on call', fix: 'Add a shift' });
  });

  it('copes with an error that is not problem JSON, and reads Retry-After', async () => {
    vi.stubGlobal('fetch', async () => new Response('<h1>Bad gateway</h1>', { status: 502, headers: { 'Retry-After': '7' } }));
    await expect(api.get('/v1/alerts')).rejects.toMatchObject({ status: 502, code: 'unexpected_response', retryAfter: 7 });
  });

  it('says when the server cannot be reached', async () => {
    vi.stubGlobal('fetch', async () => {
      throw new TypeError('failed to fetch');
    });
    await expect(api.get('/v1/alerts')).rejects.toMatchObject({ status: 0, code: 'unreachable' });
  });

  it('sends a new Idempotency-Key with every POST, unless one is given', async () => {
    const calls = mockApi({ 'POST /v1/pages': { status: 201, body: {} }, 'PUT /v1/people/a': { body: {} } });
    await api.post('/v1/pages', {});
    await api.post('/v1/pages', {});
    await api.post('/v1/pages', {}, { idempotencyKey: 'same' });
    await api.put('/v1/people/a', {});
    const keys = calls.map((call) => call.headers['Idempotency-Key']);
    expect(keys[0]).toMatch(/^[0-9a-f]{32}$/);
    expect(keys[1]).not.toBe(keys[0]);
    expect(keys[2]).toBe('same');
    expect(keys[3]).toBeUndefined();
  });

  it('returns the ETag and sends If-Match', async () => {
    const calls = mockApi({
      'GET /v1/schedules/a': { body: { name: 'A' }, headers: { ETag: '"3"' } },
      'PUT /v1/schedules/a': { status: 412, body: { code: 'changed_by_someone_else', title: 't', fix: 'f' } },
    });
    const { data, etag } = await api.getWithETag('/v1/schedules/a');
    expect(data).toEqual({ name: 'A' });
    await expect(api.put('/v1/schedules/a', {}, { ifMatch: etag! })).rejects.toMatchObject({ status: 412 });
    expect(calls[1]!.headers['If-Match']).toBe('"3"');
  });

  it('sends back a strong ETag when a proxy marked it as weak', async () => {
    mockApi({ 'GET /v1/pages/a': { body: {}, headers: { ETag: 'W/"rev-2"' } } });
    expect((await api.getWithETag('/v1/pages/a')).etag).toBe('"rev-2"');
  });

  it('accepts an empty answer', async () => {
    mockApi({ 'DELETE /v1/session': { status: 204 } });
    await expect(api.delete('/v1/session')).resolves.toBeUndefined();
  });

  it('follows next_cursor', async () => {
    mockApi({
      'GET /v1/alerts?status=triggered': { body: { items: [1], next_cursor: 'a b' } },
      'GET /v1/alerts?status=triggered&cursor=a%20b': { body: { items: [2], next_cursor: null } },
    });
    await expect(api.all('/v1/alerts?status=triggered')).resolves.toEqual([1, 2]);
  });

  it('reports a lost session, but not the answer to who is signed in', async () => {
    const listener = vi.fn();
    const stop = onUnauthorized(listener);
    mockApi({ 'GET /v1/session': { status: 401 }, 'GET /v1/alerts': { status: 401 } });
    await expect(api.get('/v1/session')).rejects.toMatchObject({ status: 401 });
    expect(listener).not.toHaveBeenCalled();
    await expect(api.get('/v1/alerts')).rejects.toMatchObject({ status: 401 });
    expect(listener).toHaveBeenCalledOnce();
    stop();
  });
});
