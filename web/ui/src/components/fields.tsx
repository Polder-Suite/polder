import {
  forwardRef,
  useId,
  type InputHTMLAttributes,
  type KeyboardEvent,
  type ReactNode,
  type SelectHTMLAttributes,
  type TextareaHTMLAttributes,
} from 'react';
import { Icon } from './Icon';

export interface FieldText {
  label: string;
  hint?: string;
  error?: string;
}

interface ControlProps {
  id: string;
  'aria-invalid': true | undefined;
  'aria-describedby': string | undefined;
}

/** The label, the hint and the error around a control. */
export function Field({ label, hint, error, children }: FieldText & { children: (props: ControlProps) => ReactNode }) {
  const id = useId();
  const message = error || hint;
  return (
    <div className={error ? 'pl-field pl-field--error' : 'pl-field'}>
      <label htmlFor={id}>{label}</label>
      {children({
        id,
        'aria-invalid': error ? true : undefined,
        'aria-describedby': message ? `${id}-message` : undefined,
      })}
      {message && <small id={`${id}-message`}>{message}</small>}
    </div>
  );
}

export type TextFieldProps = FieldText & InputHTMLAttributes<HTMLInputElement>;

export const TextField = forwardRef<HTMLInputElement, TextFieldProps>(function TextField(
  { label, hint, error, ...rest },
  ref,
) {
  return (
    <Field label={label} hint={hint} error={error}>
      {(control) => <input ref={ref} {...control} {...rest} />}
    </Field>
  );
});

export type TextAreaProps = FieldText & TextareaHTMLAttributes<HTMLTextAreaElement>;

export const TextArea = forwardRef<HTMLTextAreaElement, TextAreaProps>(function TextArea(
  { label, hint, error, ...rest },
  ref,
) {
  return (
    <Field label={label} hint={hint} error={error}>
      {(control) => <textarea ref={ref} {...control} {...rest} />}
    </Field>
  );
});

export type SelectProps = FieldText &
  SelectHTMLAttributes<HTMLSelectElement> & {
    /** Or pass `<option>` elements as children. */
    options?: { value: string; label: string }[];
  };

/**
 * A native select. Where the browser supports `appearance: base-select` the opened list is styled
 * like the rest of the app, elsewhere the system shows its own list.
 */
export const Select = forwardRef<HTMLSelectElement, SelectProps>(function Select(
  { label, hint, error, options, children, onKeyDown, ...rest },
  ref,
) {
  function keyDown(event: KeyboardEvent<HTMLSelectElement>) {
    // From an option in the opened list. Escape closes the list, not the dialog or menu around it.
    if (event.key === 'Escape' && event.target !== event.currentTarget) event.stopPropagation();
    onKeyDown?.(event);
  }
  return (
    <Field label={label} hint={hint} error={error}>
      {(control) => (
        <span className="pl-control">
          <select ref={ref} {...control} {...rest} onKeyDown={keyDown}>
            {options?.map((option) => (
              <option key={option.value} value={option.value}>
                {option.label}
              </option>
            ))}
            {children}
          </select>
          <Icon name="chevron" size={16} />
        </span>
      )}
    </Field>
  );
});

export type CheckboxProps = Omit<InputHTMLAttributes<HTMLInputElement>, 'type'> & {
  label: string;
  hint?: string;
};

export const Checkbox = forwardRef<HTMLInputElement, CheckboxProps>(function Checkbox(
  { label, hint, ...rest },
  ref,
) {
  const id = useId();
  return (
    <div className="pl-check">
      <input ref={ref} type="checkbox" id={id} aria-describedby={hint ? `${id}-hint` : undefined} {...rest} />
      <div>
        <label htmlFor={id}>{label}</label>
        {hint && <small id={`${id}-hint`}>{hint}</small>}
      </div>
    </div>
  );
});
