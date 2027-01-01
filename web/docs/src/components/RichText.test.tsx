import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { RichText } from './RichText';

function show(start: string) {
  const changed = vi.fn();
  function Holder() {
    const [value, setValue] = useState(start);
    return (
      <>
        <RichText
          label="Text"
          value={value}
          onChange={(next) => {
            changed(next);
            setValue(next);
          }}
        />
        <button type="button" onClick={() => setValue('# Theirs\n')}>
          Replace
        </button>
      </>
    );
  }
  render(<Holder />);
  return changed;
}

const text = () => screen.getByRole('textbox', { name: 'Text' });
const press = (name: string) => screen.getByRole('button', { name });

describe('RichText', () => {
  it('shows the text as it is read, without changing it', () => {
    const changed = show('## Roll back\n\nWith **care**.\n\n- [x] done\n\n<script>window.hacked = 1</script>\n\n[bad](javascript:alert(1))\n');
    expect(within(text()).getByRole('heading', { level: 3 }).textContent).toBe('Roll back');
    expect(text().querySelector('strong')?.textContent).toBe('care');
    expect(within(text()).getByRole<HTMLInputElement>('checkbox', { name: 'Done' }).checked).toBe(true);
    expect(text().querySelector('script, img')).toBeNull();
    expect(text().querySelector('a[href^="javascript"]')).toBeNull();
    expect(changed).not.toHaveBeenCalled();
  });

  it('gives Markdown back after a change', async () => {
    const user = userEvent.setup();
    const changed = show('- [ ] open\n\nother __text__\n');
    await user.click(within(text()).getByRole('checkbox'));
    expect(changed).toHaveBeenLastCalledWith('- [x] open\n\nother __text__\n');
    await user.click(press('Undo'));
    expect(changed).toHaveBeenLastCalledWith('- [ ] open\n\nother __text__\n');
  });

  it('formats from the buttons', async () => {
    const user = userEvent.setup();
    const changed = show('Steps\n');
    await user.click(press('Bullet list'));
    expect(changed).toHaveBeenLastCalledWith('- Steps\n');
    expect(press('Bullet list').getAttribute('aria-pressed')).toBe('true');
    await user.click(press('Bullet list'));
    const style = screen.getByRole('combobox', { name: 'Text style' });
    await user.click(style);
    await user.click(screen.getByRole('option', { name: 'Heading 2' }));
    expect(changed).toHaveBeenLastCalledWith('## Steps\n');
    expect(style.textContent).toBe('Heading 2');
  });

  it('puts a block on a line from the menu that / opens', async () => {
    const user = userEvent.setup();
    const changed = show('');
    await user.click(text());
    // Pasted, because jsdom does not move the cursor along with typing.
    await user.paste('/head');
    expect(screen.getByRole('listbox', { name: 'Insert' })).toBeTruthy();
    await user.keyboard('{ArrowDown}{Enter}');
    expect(screen.queryByRole('listbox', { name: 'Insert' })).toBeNull();
    await user.paste('Steps');
    expect(changed).toHaveBeenLastCalledWith('## Steps');
  });

  it('keeps the / when the menu is closed', async () => {
    const user = userEvent.setup();
    const changed = show('');
    await user.click(text());
    await user.paste('/quo');
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('listbox', { name: 'Insert' })).toBeNull();
    expect(changed).toHaveBeenLastCalledWith('/quo');
  });

  it('takes a text from outside', async () => {
    const user = userEvent.setup();
    const changed = show('Mine\n');
    await user.click(press('Replace'));
    expect(text().textContent).toContain('Theirs');
    expect(changed).not.toHaveBeenCalled();
  });

  it('adds a link with its own text', async () => {
    const user = userEvent.setup();
    const changed = show('');
    await user.click(press('Link'));
    await user.type(screen.getByLabelText('Address'), '/pages/pag_2');
    await user.type(screen.getByLabelText('Text to show'), 'the runbook');
    await user.click(press('Add link'));
    expect(changed).toHaveBeenLastCalledWith('[the runbook](/pages/pag_2)');
  });
});
