import { useEffect, useRef, useState } from 'react';
import { Button, LinkButton } from '../components/Button';
import { Avatar } from '../components/display';
import { ErrorState } from '../components/states';
import { useSession } from '../session';
import { TOKENS_PATH } from '../TokensPage';
import { PasswordDialog } from './PasswordDialog';
import { ThemeSelect } from './ThemeSelect';

export function PersonMenu() {
  const { person, signOut } = useSession();
  const [open, setOpen] = useState(false);
  const [changing, setChanging] = useState(false);
  const [error, setError] = useState<unknown>();
  const menu = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!open) return;
    function close(event: Event) {
      if (event instanceof KeyboardEvent) {
        if (event.key !== 'Escape') return;
        button.current?.focus();
      } else if (menu.current?.contains(event.target as Node)) {
        return;
      }
      setOpen(false);
    }
    const events = ['keydown', 'pointerdown', 'focusin'];
    events.forEach((name) => document.addEventListener(name, close));
    return () => events.forEach((name) => document.removeEventListener(name, close));
  }, [open]);

  return (
    <div className="pl-menu" ref={menu}>
      <button
        ref={button}
        type="button"
        className="pl-menu__button"
        aria-expanded={open}
        aria-label={`Your account, ${person.name}`}
        onClick={() => setOpen(!open)}
      >
        <Avatar name={person.name} size={32} decorative />
      </button>
      {open && (
        <div className="pl-menu__panel">
          <div>
            <strong>{person.name}</strong>
            <div className="pl-key">{person.key}</div>
          </div>
          <ThemeSelect />
          {error !== undefined && <ErrorState error={error} />}
          <LinkButton variant="secondary" href={TOKENS_PATH} onClick={() => setOpen(false)}>
            API tokens
          </LinkButton>
          <Button
            variant="secondary"
            onClick={() => {
              // The menu closes, so the focus must have a place to come back to.
              button.current?.focus();
              setOpen(false);
              setChanging(true);
            }}
          >
            Change password
          </Button>
          <Button variant="secondary" onClick={() => signOut().catch(setError)}>
            Sign out
          </Button>
        </div>
      )}
      <PasswordDialog open={changing} onClose={() => setChanging(false)} />
    </div>
  );
}
