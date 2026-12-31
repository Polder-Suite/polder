import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState, type FormEvent } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { choose } from '../testing';
import { ComboField } from './ComboField';
import { Dialog } from './Dialog';
import { Select, type SelectProps } from './Select';

const PEOPLE = [
  { value: 'noor', label: 'Noor Bakker' },
  { value: 'eva', label: 'Eva Smit' },
  { value: 'gone', label: 'Gone Away', disabled: true },
  { value: 'sam', label: 'Sam de Wit' },
  { value: 'sara', label: 'Sara Bos' },
];

function Person({ onChange, ...props }: Partial<SelectProps>) {
  const [value, setValue] = useState('eva');
  return (
    <Select
      label="Person"
      options={PEOPLE}
      value={value}
      onChange={(event) => {
        setValue(event.target.value);
        onChange?.(event);
      }}
      {...props}
    />
  );
}

describe('Select', () => {
  function show(props: Partial<SelectProps> = {}) {
    const onChange = vi.fn();
    render(<Person onChange={(event) => onChange(event.target.value)} {...props} />);
    const field = screen.getByRole<HTMLButtonElement>('combobox', { name: 'Person' });
    return { user: userEvent.setup(), field, onChange };
  }
  const expanded = (field: HTMLElement) => field.getAttribute('aria-expanded') === 'true';
  const at = (field: HTMLElement) =>
    document.getElementById(field.getAttribute('aria-activedescendant') ?? '')?.textContent;

  it('is named by its label, shows the choice and lists the options when opened', async () => {
    const { user, field, onChange } = show({ hint: 'Who to page.' });
    screen.getByRole('combobox', { name: 'Person', description: 'Who to page.' });
    expect(field.textContent).toBe('Eva Smit');
    expect(screen.queryByRole('listbox')).toBeNull();
    await user.click(field);
    expect(expanded(field)).toBe(true);
    expect(screen.getByRole('option', { selected: true }).textContent).toBe('Eva Smit');
    expect(at(field)).toBe('Eva Smit');
    await user.click(screen.getByRole('option', { name: 'Sam de Wit' }));
    expect(onChange).toHaveBeenCalledWith('sam');
    expect(expanded(field)).toBe(false);
    expect(document.activeElement).toBe(field);
  });

  it('is chosen from with the arrows, Home, End, Enter and Space, skipping what is disabled', async () => {
    const { user, field, onChange } = show();
    await user.tab();
    await user.keyboard('{Enter}');
    expect(at(field)).toBe('Eva Smit');
    await user.keyboard('{ArrowDown}');
    expect(at(field)).toBe('Sam de Wit');
    await user.keyboard('{ArrowUp}{ArrowUp}{ArrowUp}');
    expect(at(field)).toBe('Noor Bakker');
    await user.keyboard('{End}');
    expect(at(field)).toBe('Sara Bos');
    await user.keyboard('{Home}{Enter}');
    expect(onChange).toHaveBeenLastCalledWith('noor');
    expect(expanded(field)).toBe(false);
    await user.keyboard(' ');
    expect(expanded(field)).toBe(true);
    await user.keyboard('{ArrowDown} ');
    expect(onChange).toHaveBeenLastCalledWith('eva');
    expect(expanded(field)).toBe(false);
  });

  it('is found by typing, also while closed', async () => {
    const { user, field, onChange } = show();
    await user.tab();
    await user.keyboard('sar');
    expect(expanded(field)).toBe(true);
    expect(at(field)).toBe('Sara Bos');
    await user.keyboard('{Enter}');
    expect(onChange).toHaveBeenCalledWith('sara');
  });

  it('keeps the old choice on Escape, and takes the new one on Tab', async () => {
    const { user, field, onChange } = show();
    await user.tab();
    await user.keyboard('{ArrowDown}{ArrowDown}{Escape}');
    expect(expanded(field)).toBe(false);
    expect(onChange).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(field);
    await user.keyboard('{ArrowDown}{ArrowDown}');
    await user.tab();
    expect(onChange).toHaveBeenCalledWith('sam');
    expect(expanded(field)).toBe(false);
  });

  it('closes on a press next to the list, which reaches nothing else', async () => {
    const onOutside = vi.fn();
    const onChange = vi.fn();
    render(
      <div onClick={onOutside}>
        <Person onChange={(event) => onChange(event.target.value)} />
      </div>,
    );
    const user = userEvent.setup();
    const field = screen.getByRole('combobox');
    await user.click(field);
    onOutside.mockClear();
    await user.click(screen.getByRole('listbox').parentElement!);
    expect(expanded(field)).toBe(false);
    expect(onOutside).not.toHaveBeenCalled();
    expect(onChange).not.toHaveBeenCalled();
  });

  it('does not choose a disabled option', async () => {
    const { user, field, onChange } = show();
    await user.click(field);
    await user.click(screen.getByRole('option', { name: 'Gone Away' }));
    expect(onChange).not.toHaveBeenCalled();
    expect(expanded(field)).toBe(true);
  });

  it('can not be opened when disabled', async () => {
    const { user, field } = show({ disabled: true });
    await user.click(field);
    await user.tab();
    expect(expanded(field)).toBe(false);
    expect(document.activeElement).toBe(document.body);
  });

  it('takes option and group elements as children', async () => {
    render(
      <Select label="Who is paged" defaultValue="">
        <option value="">Choose one</option>
        <optgroup label="Schedules">
          <option value="schedule:1">Schedule: {'Weekdays'}</option>
        </optgroup>
        {false}
      </Select>,
    );
    const user = userEvent.setup();
    const field = screen.getByRole('combobox');
    await choose(user, field, 'schedule:1');
    expect(field.textContent).toBe('Schedule: Weekdays');
    await user.click(field);
    expect(screen.getByRole('group', { name: 'Schedules' }).textContent).toContain('Schedule: Weekdays');
  });

  it('shows the first option without a value, and a placeholder when it has one', () => {
    render(
      <>
        <Select label="First" options={PEOPLE} />
        <Select label="Empty" options={PEOPLE} placeholder="Choose a person" />
      </>,
    );
    expect(screen.getByLabelText('First').textContent).toBe('Noor Bakker');
    expect(screen.getByLabelText('Empty').textContent).toBe('Choose a person');
  });

  it('sends its value with a form, and a required one without a value stops the form', async () => {
    const user = userEvent.setup();
    const { container } = render(
      <form>
        <Select label="Person" name="person" options={PEOPLE} placeholder="Choose a person" required />
      </form>,
    );
    const form = container.querySelector('form')!;
    expect(form.checkValidity()).toBe(false);
    await choose(user, screen.getByRole('combobox'), 'sam');
    expect(form.checkValidity()).toBe(true);
    expect(new FormData(form).get('person')).toBe('sam');
  });

  it('marks an error and says what is wrong', () => {
    render(<Select label="Person" options={PEOPLE} error="Choose who is paged." />);
    const field = screen.getByRole('combobox', { description: 'Choose who is paged.' });
    expect(field.getAttribute('aria-invalid')).toBe('true');
  });

  it('closes only the list on Escape inside a dialog, which focuses the field first', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    render(
      <Dialog open title="Page someone" onClose={onClose}>
        <Select label="Person" name="person" options={PEOPLE} />
      </Dialog>,
    );
    const field = screen.getByRole('combobox');
    expect(document.activeElement).toBe(field);
    await user.keyboard('{Enter}{Escape}');
    expect(expanded(field)).toBe(false);
    expect(onClose).not.toHaveBeenCalled();
    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalled();
  });

  it('does not choose when the list is scrolled', async () => {
    const { user, field, onChange } = show();
    await user.click(field);
    fireEvent.scroll(screen.getByRole('listbox'));
    fireEvent.touchMove(screen.getByRole('option', { name: 'Sam de Wit' }));
    expect(onChange).not.toHaveBeenCalled();
    expect(expanded(field)).toBe(true);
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
