import { useProductUrl, useWorkspaces } from '@polder/ui';

/** The page of a service in Catalog. The key comes from outside, so it can hold anything. */
export function catalogHref(catalog: string, service: string): string | null {
  // A browser reads these as "this folder" and "one folder up", also when they are encoded.
  if (['', '.', '..'].includes(service)) return null;
  // With a plain dot, the server would look for a file with this name.
  return `${catalog}/services/${encodeURIComponent(service).replaceAll('.', '%2E')}`;
}

/** The key of a service, and a link when this installation has Catalog. */
export function ServiceKey({ service, className }: { service: string; className?: string }) {
  const catalog = useProductUrl('catalog');
  const { carry } = useWorkspaces();
  const found = catalog ? catalogHref(catalog, service) : null;
  const href = found && carry(found);
  return href ? (
    <a className={className} href={href}>
      {service}
    </a>
  ) : (
    <span className={className}>{service}</span>
  );
}
