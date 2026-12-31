import { startApp } from '@polder/ui';
import './app.css';
import { CatalogMenu } from './Menu';
import { nav, routes, settings } from './routes';

startApp({ product: 'catalog', productName: 'Catalog', nav, menu: CatalogMenu, settings, routes });
