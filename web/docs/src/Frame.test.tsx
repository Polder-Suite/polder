import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { WithSession } from '@polder/ui/testing';
import { SpaceFrame } from './Frame';
import { DocsMenu } from './Menu';
import { list, mockDocs, PAYMENTS, SESSION, writes } from './testing';

const show = () =>
  render(
    <WithSession session={SESSION}>
      <DocsMenu />
      <SpaceFrame required>{(space) => <h1>{space.name}</h1>}</SpaceFrame>
    </WithSession>,
  );

describe('Spaces', () => {
  it('starts with making one, with a suggested key, and goes on to the first page', async () => {
    const user = userEvent.setup();
    let made = false;
    const calls = mockDocs({
      'GET /v1/spaces?limit=200': () => (made ? list({ ...PAYMENTS, key: 'money' }) : list()),
      'PUT /v1/spaces/money': () => {
        made = true;
        return { body: { ...PAYMENTS, key: 'money' } };
      },
    });
    show();
    await user.click(await screen.findByRole('button', { name: 'Make a space' }));
    await user.type(screen.getByLabelText('Name'), 'Payments Team');
    const key = screen.getByLabelText<HTMLInputElement>('Key');
    expect(key.value).toBe('payments-team');
    await user.clear(key);
    await user.type(key, 'money');
    await user.click(screen.getByRole('button', { name: 'Make space' }));
    await screen.findByRole('heading', { name: 'Payments' });
    expect(writes(calls)[0]!.body).toEqual({ name: 'Payments Team', description: null });
    expect(window.location.pathname + window.location.search).toBe('/new?space=money');
    expect(localStorage.getItem('polder-docs.space')).toBe('money');
  });

  it('remembers the space, and moves through the tree with the arrow keys', async () => {
    const user = userEvent.setup();
    const node = (id: string, title: string, children: unknown[] = []) => ({ id, title, kind: 'page', link: `/pages/${id}`, children });
    localStorage.setItem('polder-docs.space', 'web');
    mockDocs({
      'GET /v1/spaces?limit=200': list(PAYMENTS, { ...PAYMENTS, key: 'web', name: 'Web' }),
      'GET /v1/spaces/web/tree': { body: { items: [node('a', 'Alpha', [node('b', 'Beta')]), node('c', 'Gamma')] } },
    });
    show();
    await screen.findByRole('heading', { name: 'Web' });
    const alpha = await screen.findByRole('link', { name: 'Alpha' });
    alpha.focus();
    await user.keyboard('{ArrowDown}');
    expect(document.activeElement?.textContent).toBe('Beta');
    await user.keyboard('{ArrowLeft}');
    expect(document.activeElement).toBe(alpha);
    await user.keyboard('{ArrowLeft}');
    expect(screen.queryByRole('link', { name: 'Beta' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Pages under Alpha' }).getAttribute('aria-expanded')).toBe('false');
    await user.keyboard('{ArrowRight}{ArrowRight}');
    expect(document.activeElement?.textContent).toBe('Beta');
  });
});
