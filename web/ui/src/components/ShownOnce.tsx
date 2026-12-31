import { useRef, useState, type ReactNode } from 'react';
import { Button } from './Button';
import { TextField } from './fields';

/** A secret that the server shows once, with a button to copy it. For inside a dialog. */
export function ShownOnce({
  label,
  value,
  hint,
  onDone,
  children,
}: {
  /** Such as `Link`. */
  label: string;
  value: string;
  hint: string;
  onDone: () => void;
  /** What to do with it. */
  children: ReactNode;
}) {
  const [copied, setCopied] = useState<boolean>();
  const input = useRef<HTMLInputElement>(null);
  const what = label.toLowerCase();

  async function copy() {
    input.current?.select();
    try {
      await navigator.clipboard.writeText(value);
      setCopied(true);
    } catch {
      // The clipboard only works over https. This older way also works without it.
      setCopied(document.execCommand?.('copy') ?? false);
    }
  }

  return (
    <div className="pl-stack">
      <p>{children}</p>
      <TextField
        ref={input}
        label={label}
        hint={hint}
        value={value}
        onFocus={(event) => event.target.select()}
        autoComplete="off"
        spellCheck={false}
        autoFocus
        readOnly
      />
      <p className="pl-muted" role="status">
        {copied === true && 'Copied.'}
        {copied === false && `Copying did not work. Select the ${what} and copy it yourself.`}
      </p>
      <div className="pl-actions">
        <Button variant="secondary" onClick={onDone}>
          Done
        </Button>
        <Button icon="link" onClick={() => void copy()}>
          Copy {what}
        </Button>
      </div>
    </div>
  );
}
