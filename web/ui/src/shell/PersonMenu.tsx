import { useCallback, useRef, useState } from 'react';
import { Button, LinkButton } from '../components/Button';
import { Avatar } from '../components/display';
import { ErrorState } from '../components/states';
import { useProductUrl } from '../products';
import { useSession } from '../session';
import type { AccountPage } from './Layout';
import { ThemeSelect } from './ThemeSelect';
import { useDismiss } from './useDismiss';

export function PersonMenu({ pages }: { pages: AccountPage[] }) {
  const { person, signOut } = useSession();
  const hub = useProductUrl('hub');
  const [open, setOpen] = useState(false);
  const [error, setError] = useState<unknown>();
  const menu = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);

  const close = useCallback(() => setOpen(false), []);
  useDismiss(open, close, menu, button);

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
          {hub && (
            <LinkButton variant="secondary" href={hub}>
              Manage your account
            </LinkButton>
          )}
          {pages.map(({ label, path }) => (
            <LinkButton key={path} variant="secondary" href={path} onClick={() => setOpen(false)}>
              {label}
            </LinkButton>
          ))}
          <Button variant="secondary" onClick={() => signOut().catch(setError)}>
            Sign out
          </Button>
        </div>
      )}
    </div>
  );
}
