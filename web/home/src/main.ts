import { startGlide } from './glide';
import './home.css';
import { startBar, startLinks } from './navigation';
import { showGitHubLinks, showHubLinks, startPrice } from './page';

/** Fill this in once the repository is public. Every GitHub link on the page then appears. */
const GITHUB = '';

showGitHubLinks(GITHUB);
// Set when the page is built, see `.github/workflows/homepage.yml`.
showHubLinks(import.meta.env.VITE_HUB_URL ?? '');
startPrice();
startBar();
startLinks();
startGlide();
