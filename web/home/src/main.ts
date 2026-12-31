import { startGlide } from './glide';
import './home.css';
import { startBar, startLinks } from './navigation';
import { showGitHubLinks, startPrice } from './page';

/** Fill this in once the repository is public. Every GitHub link on the page then appears. */
const GITHUB = '';

showGitHubLinks(GITHUB);
startPrice();
startBar();
startLinks();
startGlide();
