import { LinkButton } from '../components/Button';
import { Banner } from '../components/display';
import { HUB, SIGN_IN_SETTINGS_PATH } from '../hub';
import { usePath } from '../router';
import { useSession } from '../session';

/** For who was signed in when a product from before Hub was updated. */
export function ConnectNotice() {
  const { connected_to_hub: isConnected, can, product } = useSession();
  const path = usePath();
  if (isConnected || !can('accounts:write') || path === SIGN_IN_SETTINGS_PATH) return null;
  return (
    <div className="pl-notice">
      <Banner
        tone="warning"
        title={`Connect ${product} to ${HUB}.`}
        action={
          <LinkButton variant="secondary" href={SIGN_IN_SETTINGS_PATH}>
            Connect
          </LinkButton>
        }
      >
        Until then nobody can sign in. People who are signed in stay signed in.
      </Banner>
    </div>
  );
}
