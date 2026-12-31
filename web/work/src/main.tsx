import { startApp } from '@polder/ui';
import './app.css';
import { nav, routes } from './routes';

startApp({ product: 'work', productName: 'Work', nav, routes });
