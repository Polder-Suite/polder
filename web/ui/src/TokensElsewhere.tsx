/** What is at the API tokens page of a product: tokens are made in Hub. */
import { LinkButton } from './components/Button';
import { PageHeader } from './components/states';
import { HUB } from './hub';
import { useProductUrl } from './products';

/** In every product, and the page in Hub itself. */
export const TOKENS_PATH = '/api-tokens';

export function TokensElsewhere() {
  const hub = useProductUrl('hub');
  return (
    <>
      <PageHeader title="API tokens" column>
        API tokens are made and revoked in {HUB}. One token can work on several products.
      </PageHeader>
      {hub && (
        <div>
          <LinkButton href={`${hub}${TOKENS_PATH}`}>Open API tokens in {HUB}</LinkButton>
        </div>
      )}
    </>
  );
}
