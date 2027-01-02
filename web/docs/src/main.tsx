import { startApp } from '@polder/ui';
import './app.css';
import { DocsHeader } from './Frame';
import { DocsMenu } from './Menu';
import { nav, routes, settings } from './routes';

startApp({ product: 'docs', productName: 'Docs', nav, header: DocsHeader, menu: DocsMenu, settings, routes });
