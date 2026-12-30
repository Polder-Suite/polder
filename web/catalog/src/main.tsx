import { startApp } from '@polder/ui';
import './app.css';
import { nav, routes } from './routes';

startApp({ product: 'catalog', productName: 'Catalog', nav, routes });
