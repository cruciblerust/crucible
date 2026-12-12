//! Readers of the event stream (D-049): TeamCity service messages, the
//! testdox documentation and the Open Test Reporting log, in PHP Crucible's
//! shapes, fed by the event log as the run happens. They are the lib's
//! (`crucible-report`), fed each test's outcome as its word: `pass`, `fail`,
//! `error`, `skip`, and `missing` for a step whose tool is not there.

pub use crucible_report::{Otr, Reader, TeamCity, TestDox, TestDoxTargets};
