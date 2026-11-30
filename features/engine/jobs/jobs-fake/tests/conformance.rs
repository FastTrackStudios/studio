//! The board keeps the jobs contract's promises.

use jobs_fake::BoardJobs;

jobs_conformance::suite!(BoardJobs::new);
