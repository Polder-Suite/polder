import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { WithSession } from '@polder/ui/testing';
import { list, mockDocs, PAYMENTS, SESSION, suggestion, writes } from '../testing';
import { SuggestionsPage } from './SuggestionsPage';

const show = (permissions = SESSION.permissions) =>
  render(
    <WithSession session={{ ...SESSION, permissions }}>
      <SuggestionsPage spaces={[PAYMENTS]} />
    </WithSession>,
  );
const open = 'GET /v1/suggestions?state=open&limit=20';

describe('Suggestions', () => {
  it('says clearly when accepting one no longer applies', async () => {
    const user = userEvent.setup();
    let applies = true;
    const calls = mockDocs({
      [open]: list(suggestion()),
      'GET /v1/suggestions/sug_1': () => ({ body: suggestion({ applies }) }),
      'POST /v1/suggestions/sug_1/accept': () => {
        applies = false;
        return { status: 409, body: { code: 'suggestion_does_not_apply', title: 'Changed', fix: 'Do it yourself' } };
      },
    });
    show();
    await screen.findByText('By an agent');
    await screen.findByText(/An agent for Eva Smit suggested this/);
    screen.getByText('Page the Platform team');
    screen.getByText('Page the Payments team');
    await user.click(screen.getByRole('button', { name: /^Accept/ }));
    await screen.findByText('This suggestion no longer applies.');
    expect(screen.getByRole<HTMLButtonElement>('button', { name: /^Accept/ }).disabled).toBe(true);
    screen.getByRole('button', { name: /^Reject/ });
    expect(writes(calls)).toHaveLength(1);
  });

  it('shows who was first, and rejects with a note', async () => {
    const user = userEvent.setup();
    let state = suggestion({ applies: true });
    const calls = mockDocs({
      [open]: list(suggestion(), suggestion({ id: 'sug_2', page_title: 'Other' })),
      'GET /v1/suggestions/sug_1': () => ({ body: state }),
      'GET /v1/suggestions/sug_2': { body: suggestion({ id: 'sug_2', page_title: 'Other', applies: true }) },
      'POST /v1/suggestions/sug_1/accept': () => {
        state = suggestion({ state: 'accepted', decided_by: 'eva', decided_at: '2027-01-04T12:00:00Z' });
        return { status: 409, body: { code: 'suggestion_already_decided', title: 'Decided', fix: 'Read it' } };
      },
      'POST /v1/suggestions/sug_2/reject': { body: {} },
    });
    show();
    await user.click(await screen.findByRole('button', { name: 'Accept the suggestion for Card payments failing' }));
    await screen.findByText('Someone else already decided on this suggestion.');
    screen.getByText(/Accepted by Eva Smit/);
    await user.click(screen.getByRole('button', { name: 'Reject the suggestion for Other' }));
    await user.type(screen.getByLabelText('Note'), 'Not yet');
    await user.click(screen.getByRole('button', { name: 'Reject' }));
    expect(writes(calls)[1]!.body).toEqual({ note: 'Not yet' });
  });

  it('offers no decision without the permission', async () => {
    mockDocs({ [open]: list(suggestion()), 'GET /v1/suggestions/sug_1': { body: suggestion({ applies: true }) } });
    show(['pages:read', 'spaces:read']);
    await screen.findByText('Payments owns this');
    expect(screen.queryByRole('button', { name: /^(Accept|Reject)/ })).toBeNull();
  });
});
