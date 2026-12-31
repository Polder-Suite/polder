import {
  Children,
  forwardRef,
  isValidElement,
  useId,
  useImperativeHandle,
  useRef,
  useState,
  type ButtonHTMLAttributes,
  type KeyboardEvent,
  type ReactNode,
} from 'react';
import { Field, type FieldText } from './fields';
import { Icon } from './Icon';
import { Listbox, optionId, type Option } from './Listbox';

export type SelectProps = FieldText &
  Omit<ButtonHTMLAttributes<HTMLButtonElement>, 'value' | 'defaultValue' | 'onChange' | 'children' | 'type'> & {
    value?: string | number;
    defaultValue?: string | number;
    /** Called like that of a `<select>`: the choice is in `event.target.value`. */
    onChange?: (event: { target: { value: string; name: string } }) => void;
    /** Or pass `<option>` and `<optgroup>` elements as children. */
    options?: Option[];
    children?: ReactNode;
    /** Shown while nothing is chosen. */
    placeholder?: string;
    required?: boolean;
  };

const text = (node: ReactNode): string =>
  Array.isArray(node) ? node.map(text).join('') : typeof node === 'string' || typeof node === 'number' ? `${node}` : '';

/** The `<option>` and `<optgroup>` elements among the children, as a list. */
function fromElements(children: ReactNode, group?: string): Option[] {
  return Children.toArray(children).flatMap((child) => {
    if (!isValidElement<{ value?: string | number; disabled?: boolean; label?: string; children?: ReactNode }>(child))
      return [];
    const { value, disabled, label, children: inside } = child.props;
    if (child.type === 'optgroup') return fromElements(inside, label);
    if (child.type !== 'option') return fromElements(inside, group);
    return [{ value: String(value ?? text(inside)), label: text(inside), disabled, group }];
  });
}

/** A drop-down to choose one of a set. Its list looks the same in every browser. */
export const Select = forwardRef<HTMLButtonElement, SelectProps>(function Select(props, ref) {
  const { label, hint, error, options, children, placeholder, required, name, form, ...rest } = props;
  const { value, defaultValue, onChange, onKeyDown, onKeyUp, onClick, onBlur, className, ...button } = rest;
  const id = useId();
  const all = [...(options ?? []), ...fromElements(children)];
  const [own, setOwn] = useState(defaultValue === undefined ? undefined : String(defaultValue));
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(-1);
  const field = useRef<HTMLButtonElement>(null);
  const search = useRef({ text: '', at: 0 });
  useImperativeHandle(ref, () => field.current!);

  const enabled = all.flatMap((option, index) => (option.disabled ? [] : [index]));
  const current = value === undefined ? own : String(value);
  const matching = all.findIndex((option) => option.value === current);
  // Without a placeholder the first option counts, as in a `<select>`.
  const chosen = matching >= 0 || placeholder !== undefined ? matching : (enabled[0] ?? -1);
  const now = all[chosen]?.value ?? '';

  function show(at = chosen) {
    setOpen(true);
    setActive(at >= 0 ? at : (enabled[0] ?? -1));
  }

  function close() {
    setOpen(false);
    field.current?.focus({ preventScroll: true });
  }

  function choose(index: number) {
    const option = all[index];
    if (!option || option.disabled || index === chosen) return;
    setOwn(option.value);
    onChange?.({ target: { value: option.value, name: name ?? '' } });
  }

  /** Moves this many enabled options on, without going round. */
  function step(by: number) {
    const at = enabled.indexOf(active);
    setActive(enabled[Math.max(0, Math.min(enabled.length - 1, at + by))] ?? -1);
  }

  function find(key: string) {
    const stale = Date.now() - search.current.at > 500;
    const typed = (stale ? '' : search.current.text) + key.toLowerCase();
    search.current = { text: typed, at: Date.now() };
    // The same letter again goes to the next option that starts with it.
    const same = [...typed].every((letter) => letter === typed[0]);
    const wanted = same ? typed[0]! : typed;
    const from = open ? active : chosen;
    const order = [...enabled.filter((i) => i >= from + (same ? 1 : 0)), ...enabled.filter((i) => i < from + 1)];
    const found = order.find((i) => all[i]!.label.toLowerCase().startsWith(wanted));
    if (open) setActive(found ?? active);
    else show(found);
  }

  function keyDown(event: KeyboardEvent<HTMLButtonElement>) {
    onKeyDown?.(event);
    if (event.defaultPrevented || event.ctrlKey || event.metaKey) return;
    const { key, altKey } = event;
    const searching = search.current.text !== '' && Date.now() - search.current.at <= 500;
    if (key === 'Tab') {
      if (open) choose(active);
      return setOpen(false);
    }
    if (key === 'Escape') {
      if (!open) return;
      // Closes the list, not the dialog or menu around it.
      event.stopPropagation();
      setOpen(false);
    } else if (key.length === 1 && !altKey && (key !== ' ' || searching)) {
      find(key);
    } else if (!['Enter', ' ', 'ArrowDown', 'ArrowUp', 'Home', 'End', 'PageUp', 'PageDown'].includes(key)) {
      return;
    } else if (!open) {
      if (key === 'PageUp' || key === 'PageDown') return;
      show(key === 'Home' ? enabled[0] : key === 'End' ? enabled.at(-1) : chosen);
    } else if (key === 'Enter' || key === ' ' || (key === 'ArrowUp' && altKey)) {
      choose(active);
      close();
    } else {
      const by = { ArrowDown: 1, ArrowUp: -1, PageDown: 10, PageUp: -10, Home: -all.length, End: all.length };
      step(by[key as keyof typeof by]);
    }
    // Also keeps Enter and Space from clicking the button.
    event.preventDefault();
  }

  return (
    <Field label={label} hint={hint} error={error}>
      {(control) => (
        <span className="pl-control">
          <button
            {...control}
            {...button}
            ref={field}
            type="button"
            role="combobox"
            className={className ? `pl-select ${className}` : 'pl-select'}
            value={now}
            aria-haspopup="listbox"
            aria-expanded={open}
            aria-controls={id}
            aria-required={required || undefined}
            aria-activedescendant={open && active >= 0 ? optionId(id, active) : undefined}
            onClick={(event) => {
              onClick?.(event);
              // Safari does not focus a button that is tapped.
              field.current?.focus({ preventScroll: true });
              if (open) setOpen(false);
              else show();
            }}
            onKeyDown={keyDown}
            onKeyUp={(event) => {
              onKeyUp?.(event);
              if (event.key === ' ') event.preventDefault();
            }}
            onBlur={(event) => {
              onBlur?.(event);
              setOpen(false);
            }}
          >
            <span className={chosen < 0 ? 'pl-select__value pl-muted' : 'pl-select__value'}>
              {all[chosen]?.label ?? placeholder}
            </span>
            <Icon name="chevron" size={16} />
          </button>
          {(name !== undefined || required) && (
            // Sends the value with a form, and lets the browser ask for a required one.
            <input
              className="pl-control__form"
              tabIndex={-1}
              aria-hidden="true"
              name={name}
              form={form}
              required={required}
              disabled={button.disabled}
              value={now}
              onChange={() => {}}
              onFocus={() => field.current?.focus()}
            />
          )}
          <Listbox
            id={id}
            label={`${label} options`}
            open={open}
            anchor={field}
            options={all}
            active={active}
            chosen={chosen}
            selected="chosen"
            onPick={(index) => {
              choose(index);
              close();
            }}
            onClose={close}
          />
        </span>
      )}
    </Field>
  );
});
