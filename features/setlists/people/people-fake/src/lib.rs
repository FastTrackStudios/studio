//! A people store in memory, for tests, kept by the contract's rule
//! (`People::apply`), so it keeps the same promises as the files
//! (`people-conformance`). The generated `people::FakePeopleStore` answers
//! what a test tells it; this one keeps what it's told.

use std::sync::{Mutex, MutexGuard, PoisonError};

use people::{Elsewhere, People, PeopleAction, PeopleError, PeopleProblem, PeopleStore};

pub struct MemoryPeople {
    people: Mutex<People>,
    elsewhere: Elsewhere,
}

impl MemoryPeople {
    /// Holding `people`; `elsewhere` says what else names a person.
    pub fn new(people: People, elsewhere: Elsewhere) -> MemoryPeople {
        MemoryPeople {
            people: Mutex::new(people),
            elsewhere,
        }
    }

    /// Nothing that holds it can panic halfway through a change.
    fn lock(&self) -> MutexGuard<'_, People> {
        self.people.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl PeopleStore for MemoryPeople {
    fn execute(&self, action: PeopleAction) -> Result<(), PeopleError> {
        let mut people = self.lock();
        *people = people.apply(&action, &self.elsewhere)?;
        Ok(())
    }

    fn people(&self) -> People {
        self.lock().clone()
    }

    fn problems(&self) -> Vec<PeopleProblem> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    people_conformance::suite!(|elsewhere| MemoryPeople::new(People::default(), elsewhere));
}
