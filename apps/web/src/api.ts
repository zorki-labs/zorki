import { Code, ConnectError, createClient } from '@connectrpc/connect';
import { createGrpcWebTransport } from '@connectrpc/connect-web';
import { Analysis } from './gen/zorki_pb';

const fileLimit = 1024 * 1024;
class FileLimitError extends Error {}

export function connect() {
  const values = new URLSearchParams(location.hash.slice(1));
  const token = values.get('session');
  if (location.hash)
    history.replaceState(null, '', location.pathname + location.search);
  if (!token || !/^[a-f0-9]{64}$/.test(token)) return null;

  return createClient(
    Analysis,
    createGrpcWebTransport({
      baseUrl: location.origin,
      defaultTimeoutMs: 12000,
      interceptors: [
        (next) => (request) => {
          request.header.set('authorization', `Bearer ${token}`);
          return next(request);
        },
      ],
    }),
  );
}

export async function fileMessage(file: File) {
  if (file.size > fileLimit)
    throw new FileLimitError(
      'Choose a configuration file no larger than 1 MiB.',
    );
  return {
    filename: file.name,
    contents: new Uint8Array(await file.arrayBuffer()),
  };
}

export function errorText(error: unknown) {
  if (error instanceof ConnectError) {
    if (
      error.code === Code.InvalidArgument ||
      error.code === Code.ResourceExhausted
    )
      return error.rawMessage;
    return 'The local session is unavailable. Run zorki again to open a new session.';
  }
  return error instanceof FileLimitError
    ? error.message
    : 'The configuration could not be opened.';
}
