import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { TreeNode } from '../data';
import { Tree } from './Tree';

const node = (id: string, title: string, children: TreeNode[] = []): TreeNode => ({
  id,
  title,
  emoji: null,
  kind: 'page',
  link: `/pages/${id}`,
  workspace: 'web',
  collection: 'col_1',
  children,
});

describe('The tree of pages', () => {
  it('is moved through with the arrow keys, which also open and close it', async () => {
    const user = userEvent.setup();
    render(<Tree workspace="web" label="Pages" items={[node('a', 'Alpha', [node('b', 'Beta')]), node('c', 'Gamma')]} />);
    const alpha = screen.getByRole('link', { name: 'Alpha' });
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
