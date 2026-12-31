import { useState } from 'react';
import { api, Banner, Button, ErrorState, PageHeader, TextField, useSession, useSubmit } from '@polder/ui';

export const PASSWORD_PATH = '/password';

/** Changes your own password in Polder Hub. */
export function PasswordPage() {
  const { person, has_password } = useSession();
  const [current, setCurrent] = useState('');
  const [next, setNext] = useState('');
  const [done, setDone] = useState(false);
  const { busy, error, onSubmit } = useSubmit(async () => {
    await api.put('/v1/session/password', { current_password: current, new_password: next });
    setCurrent('');
    setNext('');
    setDone(true);
  });

  if (has_password === false) {
    return (
      <PageHeader title="Change password">You sign in with GitHub, so there is no password to change.</PageHeader>
    );
  }
  return (
    <>
      <PageHeader title="Change password">Used for signing in to Polder Hub and every product.</PageHeader>
      <section className="pl-panel pl-stack pl-narrow">
        {done && (
          <Banner tone="success">Your password is changed. You are signed out everywhere else.</Banner>
        )}
        {error !== undefined && <ErrorState error={error} />}
        <form className="pl-stack" onSubmit={onSubmit} onChange={() => setDone(false)}>
          {/* Tells a password manager which password this is. */}
          <input type="text" autoComplete="username" value={person.key} readOnly hidden />
          <TextField
            label="Current password"
            type="password"
            value={current}
            onChange={(event) => setCurrent(event.target.value)}
            autoComplete="current-password"
            required
          />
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
            <Button type="submit" busy={busy}>
              Change password
            </Button>
          </div>
        </form>
      </section>
    </>
  );
}
