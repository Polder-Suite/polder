import { useId, useLayoutEffect, useRef, useState, type InputHTMLAttributes, type KeyboardEvent } from 'react';
import { Field, type FieldText } from './fields';
import { Icon } from './Icon';

export type ComboFieldProps = FieldText &
  Omit<InputHTMLAttributes<HTMLInputElement>, 'value' | 'onChange' | 'onClick' | 'onBlur' | 'onKeyDown' | 'list'> & {
    value: string;
    onChange: (value: string) => void;
    /** What can be picked. Any other text can be typed too. */
    suggestions: string[];
  };

/** A text field with a list of suggestions under it. */
export function ComboField({ value, onChange, suggestions, label, hint, error, ...rest }: ComboFieldProps) {
  const id = useId();
  const [open, setOpen] = useState(false);
  /** Only what was typed narrows the list. Opening it again shows everything. */
  const [typed, setTyped] = useState(false);
  const [active, setActive] = useState(-1);
  const [up, setUp] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLUListElement>(null);

  const wanted = typed ? value.trim().toLowerCase() : '';
  const matches = suggestions.filter((each) => each.toLowerCase().includes(wanted));
  const shown = open && matches.length > 0;

  function show(narrow: boolean, at = -1) {
    setOpen(true);
    setTyped(narrow);
    setActive(at);
  }

  function choose(choice: string) {
    onChange(choice);
    setOpen(false);
  }

  function onKeyDown(event: KeyboardEvent) {
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      if (suggestions.length === 0) return;
      event.preventDefault();
      const down = event.key === 'ArrowDown';
      if (!shown) show(false, down ? 0 : suggestions.length - 1);
      else if (active < 0) setActive(down ? 0 : matches.length - 1);
      else setActive((active + (down ? 1 : -1) + matches.length) % matches.length);
    } else if (event.key === 'Enter' && shown) {
      const choice = matches[active];
      // With nothing picked, Enter sends the form as usual.
      if (choice === undefined) return setOpen(false);
      event.preventDefault();
      choose(choice);
    } else if (event.key === 'Escape' && shown) {
      // Closes the list, not the dialog around it.
      event.preventDefault();
      event.stopPropagation();
      setOpen(false);
    }
  }

  // Above the field when there is no room for it below.
  useLayoutEffect(() => {
    if (!shown) return setUp(false);
    const field = input.current!.getBoundingClientRect();
    const below = window.innerHeight - field.bottom;
    setUp(below < list.current!.offsetHeight + 8 && field.top > below);
  }, [shown, matches.length]);

  useLayoutEffect(() => {
    if (shown && active >= 0) list.current?.children[active]?.scrollIntoView?.({ block: 'nearest' });
  }, [shown, active]);

  return (
    <Field label={label} hint={hint} error={error}>
      {(control) => (
        <span className="pl-control">
          <input
            {...control}
            {...rest}
            ref={input}
            value={value}
            role="combobox"
            autoComplete="off"
            spellCheck={false}
            aria-autocomplete="list"
            aria-expanded={shown}
            aria-controls={id}
            aria-activedescendant={shown && matches[active] !== undefined ? `${id}-${active}` : undefined}
            onChange={(event) => {
              onChange(event.target.value);
              show(true);
            }}
            onClick={() => show(false)}
            onBlur={() => setOpen(false)}
            onKeyDown={onKeyDown}
          />
          {suggestions.length > 0 && <Icon name="chevron" size={16} />}
          <ul
            ref={list}
            id={id}
            role="listbox"
            aria-label={`${label} suggestions`}
            className={up ? 'pl-listbox pl-listbox--up' : 'pl-listbox'}
            hidden={!shown}
            // Keeps the focus in the field.
            onMouseDown={(event) => event.preventDefault()}
          >
            {matches.map((each, index) => (
              <li
                key={each}
                id={`${id}-${index}`}
                role="option"
                aria-selected={index === active}
                onClick={() => choose(each)}
              >
                {each}
              </li>
            ))}
          </ul>
        </span>
      )}
    </Field>
  );
}
