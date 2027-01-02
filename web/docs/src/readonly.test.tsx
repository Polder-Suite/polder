import { render, screen } from '@testing-library/react';
import { WithWorkspaces } from '@polder/ui/testing';
import type { ReactNode } from 'react';
import { describe, expect, it } from 'vitest';
import { NewPage } from './pages/NewPage';
import { PageView } from './pages/PageView';
import { list, mockDocs, PAYMENTS, SESSION, writes } from './testing';

const READ_ONLY = /You can read this, but not change it. An admin of/;

function show(page: ReactNode) {
  const calls = mockDocs({ 'GET /v1/workspaces': list({ ...PAYMENTS, private: false, can_change: false }) });
  render(<WithWorkspaces session={SESSION}>{page}</WithWorkspaces>);
  return calls;
}

describe('Docs for someone who can only read', () => {
  it('shows a page without ways to change it', async () => {
    show(<PageView id="pag_1" />);
    await screen.findByRole('heading', { level: 1 });
    await screen.findByText(READ_ONLY);
    expect(screen.queryByRole('link', { name: /Edit|New page/ })).toBeNull();
    expect(screen.queryByRole('button', { name: /Actions for|Archive|Move/ })).toBeNull();
  });

  it('has nothing to write on at the address of a new page', async () => {
    const calls = show(<NewPage />);
    await screen.findByText(READ_ONLY);
    expect(screen.queryByRole('textbox')).toBeNull();
    expect(writes(calls)).toEqual([]);
  });
});
