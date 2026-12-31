import { useState } from 'react';
import { api } from '../api';
import { Button } from '../components/Button';
import { Dialog } from '../components/Dialog';
import { Banner } from '../components/display';
import { TextField } from '../components/fields';
import { ErrorState } from '../components/states';
import { useSession } from '../session';
import { HUB } from '../hub';
import { useSubmit } from './Gate';

/** Changes your own password. */
export function PasswordDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { sign_in: signIn } = useSession();
  return (
    <Dialog open={open} title={signIn.password === 'set' ? 'Change password' : 'Choose a password'} onClose={onClose}>
      <PasswordForm onClose={onClose} />
    </Dialog>
  );
}

function PasswordForm({ onClose }: { onClose: () => void }) {
  const { person, product, sign_in: signIn } = useSession();
  const isFirst = signIn.password === 'none';
  const [current, setCurrent] = useState('');
  const [next, setNext] = useState('');
  const [done, setDone] = useState(false);
  const { busy, error, onSubmit } = useSubmit(async () => {
    await api.put('/v1/session/password', { current_password: isFirst ? undefined : current, new_password: next });
    setDone(true);
  });

  if (done) {
    return (
      <div className="pl-stack">
        <Banner tone="success">Your password is changed. You are signed out everywhere else.</Banner>
        <div className="pl-actions">
          <Button autoFocus onClick={onClose}>
            Done
          </Button>
        </div>
      </div>
    );
  }
  return (
    <form className="pl-stack" onSubmit={onSubmit}>
      {error !== undefined && <ErrorState error={error} />}
      {/* Tells a password manager which password this is. */}
      <input type="text" autoComplete="username" value={person.key} readOnly hidden />
      {signIn.with && (
        <p>
          This is the password of {product} itself, for when {HUB} does not work. You change the one of {HUB} there.
        </p>
      )}
      {!isFirst && (
        <TextField
          label="Current password"
          type="password"
          value={current}
          onChange={(event) => setCurrent(event.target.value)}
          autoComplete="current-password"
          required
        />
      )}
      <TextField
        label="New password"
        hint="At least 12 characters. This signs you out everywhere else."
        type="password"
        value={next}
        onChange={(event) => setNext(event.target.value)}
        autoComplete="new-password"
        minLength={12}
        maxLength={200}
        required
      />
      <div className="pl-actions">
        <Button variant="secondary" onClick={onClose}>
          Cancel
        </Button>
        <Button type="submit" busy={busy}>
          {isFirst ? 'Save password' : 'Change password'}
        </Button>
      </div>
    </form>
  );
}
