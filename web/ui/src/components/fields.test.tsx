import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState, type FormEvent } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { ComboField } from './ComboField';
import { Dialog } from './Dialog';
import { Select } from './fields';

const PEOPLE = [
  { value: 'noor', label: 'Noor Bakker' },
  { value: 'eva', label: 'Eva Smit' },
];

describe('Select', () => {
  it('is named by its label and takes a choice', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(<Select label="Person" hint="Who to page." options={PEOPLE} onChange={(event) => onChange(event.target.value)} />);
    const field = screen.getByRole<HTMLSelectElement>('combobox', { name: 'Person', description: 'Who to page.' });
    await user.tab();
    expect(document.activeElement).toBe(field);
    await user.selectOptions(field, 'Eva Smit');
    expect(onChange).toHaveBeenCalledWith('eva');
  });

  it('can not be chosen from when disabled', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(<Select label="Person" options={PEOPLE} disabled onChange={onChange} />);
    await user.selectOptions(screen.getByLabelText('Person'), 'eva');
    await user.tab();
    expect(document.activeElement).toBe(document.body);
    expect(onChange).not.toHaveBeenCalled();
  });

  it('keeps Escape from an option inside the opened list, so a dialog stays open', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    render(
      <Dialog open title="Page someone" onClose={onClose}>
        <Select label="Person" options={PEOPLE} />
      </Dialog>,
    );
    // A browser focuses the option in the opened list, which jsdom can not.
    fireEvent.keyDown(screen.getByRole('option', { name: 'Eva Smit' }), { key: 'Escape' });
    expect(onClose).not.toHaveBeenCalled();
    screen.getByLabelText('Person').focus();
    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalled();
  });
});

function Services({ onSubmit, onClose }: { onSubmit: (value: string) => void; onClose: () => void }) {
  const [value, setValue] = useState('');
  function submit(event: FormEvent) {
    event.preventDefault();
    onSubmit(value);
  }
  return (
    <Dialog open title="Test alert" onClose={onClose}>
      <form onSubmit={submit}>
        <ComboField label="Service" value={value} onChange={setValue} suggestions={['checkout-api', 'ledger', 'web']} />
        <button>Send</button>
      </form>
    </Dialog>
  );
}

describe('ComboField', () => {
  function show() {
    const onSubmit = vi.fn();
    const onClose = vi.fn();
    render(<Services onSubmit={onSubmit} onClose={onClose} />);
    const field = screen.getByRole<HTMLInputElement>('combobox', { name: 'Service' });
    return { user: userEvent.setup(), field, onSubmit, onClose };
  }
  const options = () => screen.queryAllByRole('option').map((option) => option.textContent);

  it('is chosen from with the keyboard: type to narrow, arrows and Enter', async () => {
    const { user, field, onSubmit } = show();
    expect(field.getAttribute('aria-expanded')).toBe('false');
    await user.keyboard('e');
    expect(options()).toEqual(['checkout-api', 'ledger', 'web']);
    await user.keyboard('d');
    expect(options()).toEqual(['ledger']);
    await user.keyboard('{ArrowDown}');
    expect(field.getAttribute('aria-activedescendant')).toBe(screen.getByRole('option', { selected: true }).id);
    await user.keyboard('{Enter}');
    expect(field.value).toBe('ledger');
    expect(field.getAttribute('aria-expanded')).toBe('false');
    expect(onSubmit).not.toHaveBeenCalled();
    // Opening it again shows everything.
    await user.keyboard('{ArrowUp}');
    expect(options()).toEqual(['checkout-api', 'ledger', 'web']);
  });

  it('keeps any other text, and Enter then sends the form', async () => {
    const { user, onSubmit } = show();
    await user.keyboard('billing{Enter}');
    expect(options()).toEqual([]);
    expect(onSubmit).toHaveBeenCalledWith('billing');
  });

  it('closes the list on the first Escape and the dialog on the second', async () => {
    const { user, onClose } = show();
    await user.keyboard('{ArrowDown}');
    await user.keyboard('{Escape}');
    expect(options()).toEqual([]);
    expect(onClose).not.toHaveBeenCalled();
    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalled();
  });

  it('is chosen from with the pointer', async () => {
    const { user, field } = show();
    await user.click(field);
    await user.click(screen.getByRole('option', { name: 'web' }));
    expect(field.value).toBe('web');
    expect(document.activeElement).toBe(field);
  });
});
