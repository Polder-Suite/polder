import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { navigate } from '@polder/ui';
import { WithSession, type Reply } from '@polder/ui/testing';
import { found, mockDocs, page, SESSION, writes } from '../testing';
import { EditPage } from './EditPage';

const conflict: Reply = { status: 412, body: { code: 'changed_by_someone_else', title: 'Changed', fix: 'Read again' } };
const show = () =>
  render(
    <WithSession session={SESSION}>
      <EditPage id="pag_1" />
    </WithSession>,
  );
const field = () => screen.getByRole<HTMLTextAreaElement>('textbox', { name: 'Text' });
/** The tests type in the Markdown. The editor that shows the text has its own tests. */
const markdown = async (user: ReturnType<typeof userEvent.setup>) => {
  await user.click(await screen.findByRole('button', { name: 'More' }));
  await user.click(screen.getByRole('button', { name: 'Edit as Markdown' }));
};
const BASE = 'one\n\ntwo\n\nthree\n';
const KEY = 'polder-docs.draft.noor.pag_1';

async function replace(user: ReturnType<typeof userEvent.setup>, from: string, to: string) {
  const area = field();
  await user.clear(area);
  await user.click(area);
  await user.paste(BASE.replace(from, to));
}

describe('Editing a page', () => {
  it('keeps the text on a 412, shows what changed and can put both together', async () => {
    const user = userEvent.setup();
    let theirs = page({ body: BASE, sections: [] });
    const calls = mockDocs({
      'GET /v1/pages/pag_1': () => found(theirs),
      'PATCH /v1/pages/pag_1': (call) => {
        if (call.headers['If-Match'] === '"rev-2"') return found({ ...theirs, revision: 3 });
        theirs = page({ body: BASE.replace('three', 'THEIRS'), sections: [], revision: 2 });
        return conflict;
      },
    });
    show();
    await markdown(user);
    await replace(user, 'one', 'MINE');
    await user.click(screen.getByRole('button', { name: 'Save' }));

    await screen.findByText('Someone else changed this page while you were editing.');
    expect(field().value).toBe('MINE\n\ntwo\n\nthree\n');
    screen.getByRole('group', { name: 'What they changed' });
    screen.getByRole('group', { name: 'What you changed' });
    expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Save' }).disabled).toBe(true);
    expect(localStorage.getItem(KEY)).toContain('MINE');

    await user.click(screen.getByRole('button', { name: 'Put my changes into theirs' }));
    expect(field().value).toBe('MINE\n\ntwo\n\nTHEIRS\n');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(writes(calls)).toHaveLength(2));
    const sent = writes(calls)[1]!.body as { edits: { find: string; replace: string }[] };
    // A small edit, not the whole page.
    expect(sent.edits).toEqual([{ find: 'one\n', replace: 'MINE\n' }]);
    await waitFor(() => expect(localStorage.getItem(KEY)).toBeNull());
  });

  it('never loses text when the person takes theirs', async () => {
    const user = userEvent.setup();
    let theirs = page({ body: BASE, sections: [] });
    mockDocs({
      'GET /v1/pages/pag_1': () => found(theirs),
      'PATCH /v1/pages/pag_1': () => {
        theirs = page({ body: BASE.replace('one', 'THEIRS'), sections: [], revision: 2 });
        return conflict;
      },
    });
    show();
    await markdown(user);
    await replace(user, 'one', 'MINE');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await user.click(await screen.findByRole('button', { name: 'Use their text' }));
    expect(field().value).toContain('THEIRS');
    expect(screen.getByRole<HTMLTextAreaElement>('textbox', { name: 'Your text' }).value).toContain('MINE');
    expect(localStorage.getItem(KEY)).toContain('MINE');
    await user.click(screen.getByRole('button', { name: 'Bring my text back' }));
    expect(field().value).toContain('MINE');
  });

  it('overwrites what someone else saved, on top of the newest revision', async () => {
    const user = userEvent.setup();
    let theirs = page({ body: BASE, sections: [] });
    const calls = mockDocs({
      'GET /v1/pages/pag_1': () => ({ ...found(theirs), headers: { ETag: `"rev-${theirs.revision}"` } }),
      'PATCH /v1/pages/pag_1': (call) => {
        if (call.headers['If-Match'] === '"rev-2"') return found({ ...theirs, revision: 3 });
        theirs = page({ body: BASE.replace('one', 'THEIRS'), sections: [], revision: 2 });
        return conflict;
      },
    });
    show();
    await markdown(user);
    await replace(user, 'one', 'MINE');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await user.click(await screen.findByRole('button', { name: 'Overwrite with mine' }));

    await waitFor(() => expect(writes(calls)).toHaveLength(2));
    const sent = writes(calls)[1]!;
    expect(sent.headers['If-Match']).toBe('"rev-2"');
    // From their text to mine.
    expect(sent.body).toEqual({ edits: [{ find: 'THEIRS\n', replace: 'MINE\n' }] });
    await waitFor(() => expect(localStorage.getItem(KEY)).toBeNull());
  });

  it('keeps the text when overwriting fails', async () => {
    const user = userEvent.setup();
    mockDocs({
      'GET /v1/pages/pag_1': found(page({ body: BASE, sections: [] })),
      'PATCH /v1/pages/pag_1': conflict,
    });
    show();
    await markdown(user);
    await replace(user, 'one', 'MINE');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await user.click(await screen.findByRole('button', { name: 'Overwrite with mine' }));
    await screen.findByText('Someone else changed this page while you were editing.');
    expect(field().value).toContain('MINE');
    expect(localStorage.getItem(KEY)).toContain('MINE');
  });

  it('offers the draft again, and removes it after saving', async () => {
    const user = userEvent.setup();
    const calls = mockDocs({
      'GET /v1/pages/pag_1': found(page({ body: BASE, sections: [] })),
      'PATCH /v1/pages/pag_1': found(page({ revision: 2 })),
    });
    const first = show();
    await markdown(user);
    await replace(user, 'two', 'kept');
    await user.click(screen.getByRole('button', { name: 'Page settings' }));
    await user.type(screen.getByLabelText('Note about this change'), 'Why');
    await user.click(screen.getByRole('button', { name: 'Done' }));
    first.unmount();

    show();
    await user.click(await screen.findByRole('button', { name: 'Continue with them' }));
    await markdown(user);
    expect((await screen.findByRole<HTMLTextAreaElement>('textbox', { name: 'Text' })).value).toContain('kept');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(writes(calls)).toHaveLength(1));
    expect(writes(calls)[0]!.body).toMatchObject({ note: 'Why' });
    await waitFor(() => expect(localStorage.getItem(KEY)).toBeNull());
  });

  it('asks before unsaved text is left inside the app', async () => {
    const user = userEvent.setup();
    mockDocs({ 'GET /v1/pages/pag_1': found(page({ body: BASE, sections: [] })) });
    window.history.replaceState(null, '', '/pages/pag_1/edit');
    show();
    await markdown(user);
    await user.type(await screen.findByRole('textbox', { name: 'Text' }), 'more');
    const ask = vi.fn(() => false);
    vi.stubGlobal('confirm', ask);
    navigate('/search');
    expect(window.location.pathname).toBe('/pages/pag_1/edit');
    const reload = new Event('beforeunload', { cancelable: true });
    window.dispatchEvent(reload);
    expect(reload.defaultPrevented).toBe(true);
    ask.mockReturnValue(true);
    navigate('/search');
    expect(window.location.pathname).toBe('/search');
    expect(localStorage.getItem(KEY)).toContain('more');
  });

  it('suggests a change instead, with the revision it was written for', async () => {
    const user = userEvent.setup();
    const calls = mockDocs({
      'GET /v1/pages/pag_1': found(page({ body: BASE, sections: [] })),
      'POST /v1/pages/pag_1/suggestions': { status: 201, body: {} },
    });
    show();
    await markdown(user);
    await replace(user, 'two', 'better');
    await user.click(screen.getByRole('button', { name: 'Suggest changes' }));
    await waitFor(() => expect(writes(calls)).toHaveLength(1));
    expect(writes(calls)[0]!.body).toEqual({ edits: [{ find: 'two\n', replace: 'better\n' }], revision: 1 });
    expect(writes(calls)[0]!.headers['Idempotency-Key']).toBeTruthy();
  });

  it('keeps the title and the settings with the page', async () => {
    const user = userEvent.setup();
    const calls = mockDocs({
      'GET /v1/pages/pag_1': found(page({ title: 'Old', body: BASE, sections: [] })),
      'PATCH /v1/pages/pag_1': found(page({ revision: 2 })),
    });
    show();
    const title = await screen.findByRole('textbox', { name: 'Title' });
    await user.clear(title);
    // Enter goes on to the text and does not save.
    await user.type(title, 'New{Enter}');
    expect(writes(calls)).toHaveLength(0);
    expect(document.activeElement).toBe(screen.getByRole('textbox', { name: 'Text' }));
    await user.click(screen.getByRole('button', { name: 'Page settings' }));
    await user.type(screen.getByLabelText('Services'), 'checkout');
    // Enter closes the settings and does not save either.
    await user.keyboard('{Enter}');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(writes(calls)).toHaveLength(0);
    await user.click(title);
    await user.keyboard('{Control>}s{/Control}');
    await waitFor(() => expect(writes(calls).length).toBeGreaterThan(0));
    expect(writes(calls)[0]!.body).toMatchObject({ title: 'New', services: ['checkout'] });
  });
});
