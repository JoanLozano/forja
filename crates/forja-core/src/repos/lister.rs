//! Listado paginado de los repos de una cuenta.

use std::future::Future;

use octocrab::Octocrab;
use secrecy::SecretString;
use serde::Serialize;

use super::{RepoSummary, Result};

/// Repos por pagina (maximo de la API).
pub const PER_PAGE: u8 = 100;

/// Tope de paginas, para no entrar en un bucle infinito ante una respuesta anomala.
const MAX_PAGES: u32 = 100;

#[derive(Serialize)]
struct Query {
    affiliation: &'static str,
    sort: &'static str,
    per_page: u8,
    page: u32,
}

/// Lista los repos a los que tiene acceso la cuenta dueña del token.
pub struct RepoLister {
    crab: Octocrab,
}

impl RepoLister {
    /// Crea el cliente con el token de una cuenta.
    ///
    /// # Errors
    /// Falla si no se puede construir el cliente HTTP.
    pub fn new(token: &SecretString) -> Result<Self> {
        let crab = Octocrab::builder().personal_token(token.clone()).build()?;
        Ok(Self { crab })
    }

    /// Devuelve todos los repos: propios, de colaboracion y de organizaciones.
    ///
    /// Las organizaciones que restringen OAuth Apps de terceros no aparecen
    /// hasta que un administrador apruebe la app.
    ///
    /// # Errors
    /// [`super::Error::Unauthorized`] si el token no sirve,
    /// [`super::Error::RateLimited`] si se agoto el limite, u otro error de red o API.
    pub async fn list(&self) -> Result<Vec<RepoSummary>> {
        collect_pages(|page| self.fetch(page)).await
    }

    async fn fetch(&self, page: u32) -> Result<Vec<RepoSummary>> {
        let query = Query {
            affiliation: "owner,collaborator,organization_member",
            sort: "full_name",
            per_page: PER_PAGE,
            page,
        };
        Ok(self.crab.get("/user/repos", Some(&query)).await?)
    }
}

/// Pide paginas (desde la 1) hasta que una venga incompleta o vacia.
///
/// # Errors
/// Propaga el primer error de `fetch`.
pub async fn collect_pages<F, Fut>(mut fetch: F) -> Result<Vec<RepoSummary>>
where
    F: FnMut(u32) -> Fut,
    Fut: Future<Output = Result<Vec<RepoSummary>>>,
{
    let mut all = Vec::new();
    for page in 1..=MAX_PAGES {
        let items = fetch(page).await?;
        let full = items.len() >= usize::from(PER_PAGE);
        all.extend(items);
        if !full {
            break;
        }
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::repos::model::fixtures::repo;

    fn pages(sizes: &[usize]) -> impl Fn(u32) -> std::future::Ready<Result<Vec<RepoSummary>>> + '_ {
        move |page| {
            let n = sizes.get(page as usize - 1).copied().unwrap_or(0);
            let items = (0..n)
                .map(|i| repo("ana", "User", &format!("r{page}-{i}")))
                .collect();
            std::future::ready(Ok(items))
        }
    }

    #[tokio::test]
    async fn stops_after_first_incomplete_page() {
        let calls = Cell::new(0);
        let fetch = pages(&[100, 100, 7, 50]);
        let all = collect_pages(|p| {
            calls.set(calls.get() + 1);
            fetch(p)
        })
        .await
        .unwrap();
        assert_eq!(all.len(), 207);
        assert_eq!(calls.get(), 3);
    }

    #[tokio::test]
    async fn empty_account_makes_one_request() {
        let all = collect_pages(pages(&[])).await.unwrap();
        assert_eq!(all.len(), 0);
    }

    #[tokio::test]
    async fn error_on_a_page_is_propagated() {
        let res =
            collect_pages(|_| std::future::ready(Err(crate::repos::Error::Unauthorized))).await;
        assert!(matches!(res, Err(crate::repos::Error::Unauthorized)));
    }
}
