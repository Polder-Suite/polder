import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { WithSession, choose } from '@polder/ui/testing';
import { CYCLE, item, list, mockWork, PAY, SESSION, writes } from '../testing';
import { CyclesPage } from './CyclesPage';

const next = { ...CYCLE, id: 'cyc_25', name: 'Sprint 25', goal: null, state: 'planned', version: 1 };
const ITEMS = 'GET /v1/items?project=PAY&cycle=cyc_24&limit=200';

const show = () =>
  render(
    <WithSession session={SESSION}>
      <CyclesPage project={PAY} />
    </WithSession>,
  );

describe('Cycles', () => {
  it('completes the active cycle, after saying how many items are not done', async () => {
    const user = userEvent.setup();
    const calls = mockWork({
      'GET /v1/projects/PAY/cycles': list(next, CYCLE),
      [ITEMS]: list(item(1), item(2), item(3, { status_group: 'done' })),
      'POST /v1/projects/PAY/cycles/cyc_24/complete': {
        body: { cycle: CYCLE, moved: ['PAY-1', 'PAY-2'], unfinished_to: 'cyc_25' },
      },
    });
    show();
    await user.click(await screen.findByRole('button', { name: 'Complete Sprint 24' }));
    const dialog = screen.getByRole('dialog', { name: 'Complete Sprint 24' });
    await within(dialog).findByText('1 of 3 items is done. 2 items are not done.');
    await choose(user, within(dialog).getByLabelText('Move unfinished items to'), 'Sprint 25');
    await user.click(within(dialog).getByRole('button', { name: 'Complete cycle' }));
    await within(dialog).findByText('2 items moved on.');
    expect(writes(calls)[0]!.body).toEqual({ unfinished_to: 'cyc_25' });
    expect(writes(calls)[0]!.headers['If-Match']).toBe('"2"');
  });

  it('cannot start a second cycle', async () => {
    mockWork({ 'GET /v1/projects/PAY/cycles': list(next, CYCLE) });
    show();
    const start = await screen.findByRole<HTMLButtonElement>('button', { name: 'Start Sprint 25' });
    expect(start.disabled).toBe(true);
    screen.getByText('To start another cycle, complete Sprint 24 first.');
  });

  it('makes a cycle', async () => {
    const user = userEvent.setup();
    const calls = mockWork({
      'GET /v1/projects/PAY/cycles': list(),
      'POST /v1/projects/PAY/cycles': { status: 201, body: next },
    });
    show();
    await user.click(await screen.findByRole('button', { name: 'New cycle' }));
    await user.type(screen.getByLabelText('Name'), 'Sprint 25');
    await user.type(screen.getByLabelText('Starts on'), '2027-01-18');
    await user.type(screen.getByLabelText('Ends on'), '2027-01-29');
    await user.click(screen.getByRole('button', { name: 'Make cycle' }));
    expect(writes(calls)[0]!.body).toEqual({ name: 'Sprint 25', starts_on: '2027-01-18', ends_on: '2027-01-29' });
  });

  it('keeps what was typed when someone else changed the cycle', async () => {
    const user = userEvent.setup();
    let version = 2;
    const calls = mockWork({
      'GET /v1/projects/PAY/cycles': () => list(version === 2 ? CYCLE : { ...CYCLE, name: 'Theirs', version }),
      'PATCH /v1/projects/PAY/cycles/cyc_24': () => {
        version = 3;
        return { status: 412, body: { code: 'changed_by_someone_else', title: 'Changed', fix: 'x' } };
      },
    });
    show();
    await user.click(await screen.findByRole('button', { name: 'Change Sprint 24' }));
    await user.clear(screen.getByLabelText('Name'));
    await user.type(screen.getByLabelText('Name'), 'Mine');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByText('Someone else changed this cycle while you were editing.');
    expect(screen.getByLabelText<HTMLInputElement>('Name').value).toBe('Mine');
    screen.getByText('Theirs', { selector: 'blockquote' });
    expect(writes(calls)[0]!.body).toEqual({ name: 'Mine' });
  });
});
