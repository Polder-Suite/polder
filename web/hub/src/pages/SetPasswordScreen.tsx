import { useState } from 'react';
import {
  api,
  Banner,
  Button,
  ErrorState,
  Gate,
  LinkButton,
  LoadingState,
  navigate,
  TextField,
  useData,
  useLinkSecret,
  useSubmit,
  type DoorProps,
  type Session,
} from '@polder/ui';
import { GitHubButton, useGitHub } from '../github';

export const SET_PASSWORD_PATH = '/set-password';

/** The body of `POST /v1/sign-in-links/look-up`. */
interface Invitation {
  workspace: { name: string };
  person: { key: string; name: string };
  is_reset: boolean;
}

export function SetPasswordScreen({ product, current, onDone }: DoorProps) {
  const secret = useLinkSecret();
  const link = useData(secret || null, (signal) =>
    api.post<Invitation>('/v1/sign-in-links/look-up', { secret }, { signal }),
  );
  // Without an answer there is only the password.
  const setup = useData('/v1/setup', (signal) => api.get<{ github: boolean }>('/v1/setup', { signal }));
  const [isOff, setOff] = useState(false);
  const github = useGitHub({ returnTo: '/', invitation: secret, onOff: () => setOff(true) });
  const [password, setPassword] = useState('');
  const { busy, error, onSubmit } = useSubmit(async () => {
    onDone(await api.post<Session>('/v1/sign-in-links/use', { secret, password }));
    navigate('/', { replace: true });
  });

  if (!link.data || setup.loading) {
    return (
      <Gate product={product} title="Choose a password">
        {(link.loading || setup.loading) && <LoadingState />}
        {link.error !== undefined && <ErrorState error={link.error} />}
        {!secret && <Banner tone="warning">Open the link that you got again. It is no longer in the address bar.</Banner>}
        {!link.loading && !link.data && (
          <LinkButton variant="secondary" href="/">
            Go to sign in
          </LinkButton>
        )}
      </Gate>
    );
  }

  const { person, workspace, is_reset } = link.data;
  const isOther = current && (current.person.key !== person.key || current.workspace.name !== workspace.name);
  const withGitHub = !is_reset && !isOff && setup.data?.github === true;
  return (
    <Gate product={product} title={withGitHub ? 'Accept your invitation' : 'Choose a password'}>
      <p>
        For {person.name} in the workspace {workspace.name}. You are signed in after this
        {is_reset && ', and signed out everywhere else'}.
      </p>
      {isOther && (
        <Banner tone="warning">
          This browser is now signed in as {current.person.name}. That changes to {person.name}.
        </Banner>
      )}
      {error !== undefined && <ErrorState error={error} />}
      {withGitHub && (
        <>
          {github.error !== undefined && <ErrorState error={github.error} />}
          <GitHubButton busy={github.busy} onClick={() => void github.start()}>
            Join with GitHub
          </GitHubButton>
          <p>Or choose a password.</p>
        </>
      )}
      <form onSubmit={onSubmit}>
        <TextField
          label="Your key"
          hint="You sign in with this, so remember it."
          value={person.key}
          autoComplete="username"
          readOnly
        />
        <TextField
          label="Password"
          hint="At least 12 characters."
          type="password"
          value={password}
          onChange={(event) => setPassword(event.target.value)}
          autoComplete="new-password"
          minLength={12}
          maxLength={200}
          autoFocus={!withGitHub}
          required
        />
        <Button type="submit" size="large" variant={withGitHub ? 'secondary' : 'primary'} busy={busy}>
          Save and sign in
        </Button>
      </form>
    </Gate>
  );
}
