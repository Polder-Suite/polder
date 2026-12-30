import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useData } from './useData';

let hidden = false;
function setHidden(value: boolean) {
  hidden = value;
  document.dispatchEvent(new Event('visibilitychange'));
}
const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));

beforeEach(() => {
  vi.useFakeTimers();
  hidden = false;
  vi.spyOn(document, 'hidden', 'get').mockImplementation(() => hidden);
});
afterEach(() => vi.restoreAllMocks());

describe('useData', () => {
  it('loads, and keeps the old data when a refresh fails', async () => {
    const load = vi.fn().mockResolvedValueOnce('first').mockRejectedValueOnce(new Error('down')).mockResolvedValue('third');
    const { result } = renderHook(() => useData('a', load));
    expect(result.current.loading).toBe(true);
    await wait(0);
    expect(result.current).toMatchObject({ data: 'first', loading: false, error: undefined });
    await act(() => result.current.refetch());
    expect(result.current).toMatchObject({ data: 'first', error: new Error('down') });
    await act(() => result.current.refetch());
    expect(result.current).toMatchObject({ data: 'third', error: undefined });
  });

  it('drops the data of another key, and ignores its late answer', async () => {
    let answerA = (_: string) => {};
    const load = (key: string) => () =>
      key === 'a' ? new Promise<string>((resolve) => (answerA = resolve)) : Promise.resolve('B');
    const { result, rerender } = renderHook(({ key }) => useData(key, load(key)), { initialProps: { key: 'a' } });
    rerender({ key: 'b' });
    await wait(0);
    await act(async () => answerA('A'));
    expect(result.current.data).toBe('B');
  });

  it('polls, but not while the tab is hidden', async () => {
    const load = vi.fn().mockResolvedValue('x');
    const { unmount } = renderHook(() => useData('a', load, { pollMs: 1000 }));
    await wait(0);
    await wait(2000);
    expect(load).toHaveBeenCalledTimes(3);
    act(() => setHidden(true));
    await wait(5000);
    expect(load).toHaveBeenCalledTimes(3);
    await act(async () => setHidden(false));
    expect(load).toHaveBeenCalledTimes(4);
    unmount();
    await wait(5000);
    expect(load).toHaveBeenCalledTimes(4);
  });

  it('does nothing without a key', async () => {
    const load = vi.fn();
    const { result } = renderHook(() => useData(null, load));
    await wait(0);
    expect(load).not.toHaveBeenCalled();
    expect(result.current.loading).toBe(false);
  });
});
