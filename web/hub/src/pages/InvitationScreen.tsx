import { api, Banner, ErrorState, Gate, LinkButton, LoadingState, useData, useLinkSecret, type DoorProps } from '@polder/ui';
import { GitHubButton, useGitHub } from '../github';
import { GoogleButton } from '../google';

export const INVITATION_PATH = '/invitation';

/** The body of `POST /v1/sign-in-links/look-up`. */
interface Invitation {
  organisation: { name: string };
  person: { key: string; name: string };
}

/** Where an invitation link goes. */
export function InvitationScreen({ product, current }: DoorProps) {
  const secret = useLinkSecret();
  const link = useData(secret || null, (signal) =>
    api.post<Invitation>('/v1/sign-in-links/look-up', { secret }, { signal }),
  );
  const github = useGitHub({ returnTo: '/', invitation: secret });
  const title = 'Accept your invitation';

  if (!link.data) {
    return (
      <Gate product={product} title={title}>
        {link.loading && <LoadingState />}
        {link.error !== undefined && <ErrorState error={link.error} />}
        {!secret && <Banner tone="warning">Open the link that you got again. It is no longer in the address bar.</Banner>}
        {!link.loading && (
          <LinkButton variant="secondary" href="/">
            Go to sign in
          </LinkButton>
        )}
      </Gate>
    );
  }

  const { person, organisation } = link.data;
  return (
    <Gate product={product} title={title}>
      <p>
        For {person.name} in the organisation {organisation.name}.
      </p>
      {current && (
        <Banner tone="warning">
          This browser is now signed in as {current.person.name} in {current.organisation.name}. That changes when you
          log in.
        </Banner>
      )}
      {github.error !== undefined && <ErrorState error={github.error} />}
      <GitHubButton busy={github.busy} onClick={() => void github.start()} />
      <GoogleButton />
    </Gate>
  );
}
