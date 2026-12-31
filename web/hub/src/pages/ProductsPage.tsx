import { useState } from 'react';
import {
  api,
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Loaded,
  PageHeader,
  Time,
  useData,
  useSession,
} from '@polder/ui';
import type { Product } from '../products';

/** The products of this Hub, and where you signed in. */
export function ProductsPage() {
  const { can } = useSession();
  const isAdmin = can('accounts:write');
  const products = useData('/v1/products', (signal) => api.all<Product>('/v1/products', { signal }));
  const [removing, setRemoving] = useState<Product>();
  return (
    <>
      <PageHeader title="Products">Where you can sign in with Polder Hub.</PageHeader>
      <Loaded data={products}>
        {(items) =>
          items.length === 0 ? (
            <EmptyState title="No product is connected yet">
              {isAdmin
                ? 'Open “Sign-in settings” in a product, in the menu under your initials, and fill in the address of this Hub.'
                : 'An administrator can connect one.'}
            </EmptyState>
          ) : (
            <div className="pl-scroll">
              <table className="pl-table">
                <thead>
                  <tr>
                    <th scope="col">Name</th>
                    <th scope="col">Address</th>
                    <th scope="col">You signed in</th>
                    {isAdmin && (
                      <>
                        <th scope="col">Last contact</th>
                        <th scope="col">Approved by</th>
                        <th scope="col">
                          <span className="pl-hidden">Actions</span>
                        </th>
                      </>
                    )}
                  </tr>
                </thead>
                <tbody>
                  {items.map((product) => (
                    <tr key={product.id}>
                      <th scope="row">
                        <a href={product.address}>{product.name}</a>
                      </th>
                      <td>{product.address}</td>
                      <td>
                        {product.last_sign_in_at ? (
                          <Time value={product.last_sign_in_at} />
                        ) : (
                          <span className="pl-muted">Not yet</span>
                        )}
                      </td>
                      {isAdmin && (
                        <>
                          <td>{product.last_contact_at && <Time value={product.last_contact_at} />}</td>
                          <td>{product.approved_by}</td>
                          <td>
                            <div className="pl-table__actions">
                              <Button variant="quiet" onClick={() => setRemoving(product)}>
                                Remove<span className="pl-hidden"> {product.name}</span>
                              </Button>
                            </div>
                          </td>
                        </>
                      )}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )
        }
      </Loaded>
      {removing && (
        <RemoveDialog
          product={removing}
          onClose={() => setRemoving(undefined)}
          onRemoved={() => {
            setRemoving(undefined);
            void products.refetch();
          }}
        />
      )}
    </>
  );
}

function RemoveDialog(props: { product: Product; onClose: () => void; onRemoved: () => void }) {
  const { product } = props;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  async function remove() {
    setBusy(true);
    setError(undefined);
    try {
      await api.delete(`/v1/products/${encodeURIComponent(product.id)}`);
      props.onRemoved();
    } catch (caught) {
      setError(caught);
      setBusy(false);
    }
  }
  return (
    <Dialog open title={`Remove ${product.name}`} onClose={props.onClose}>
      <div className="pl-stack">
        {error !== undefined && <ErrorState error={error} />}
        <p>
          Nobody can sign in to {product.name} with Polder Hub anymore. Only its administrators still get in, with the
          password that they have there.
        </p>
        <p>
          Does {product.name} still run? Then disconnect it there instead, in “Sign-in settings”. That brings back the
          passwords of everybody, and removes it here too.
        </p>
        <div className="pl-actions">
          <Button variant="secondary" autoFocus onClick={props.onClose}>
            Cancel
          </Button>
          <Button variant="danger" busy={busy} onClick={() => void remove()}>
            Remove
          </Button>
        </div>
      </div>
    </Dialog>
  );
}
