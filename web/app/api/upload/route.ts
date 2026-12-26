import { transferRoute } from '../_shared/transfer';

export const runtime = 'nodejs';
export const maxDuration = 300;

const forward = transferRoute('upload');
export { forward as GET, forward as POST, forward as PUT, forward as DELETE };
