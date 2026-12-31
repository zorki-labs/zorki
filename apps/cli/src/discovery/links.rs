#[cfg(unix)]
mod unix;
#[cfg(any(test, not(unix)))]
mod unsupported;

#[cfg(unix)]
pub(super) use unix::ReviewLinks;
#[cfg(not(unix))]
pub(super) use unsupported::ReviewLinks;

#[cfg(all(test, unix))]
mod tests;
