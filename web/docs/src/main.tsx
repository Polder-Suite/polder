import { startApp } from '@polder/ui';
import './app.css';
import { DocsMenu } from './Menu';
import { nav, routes, settings } from './routes';

startApp({ product: 'docs', productName: 'Docs', nav, menu: DocsMenu, settings, routes });
