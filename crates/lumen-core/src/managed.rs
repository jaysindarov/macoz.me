//! "Is this machine managed?" — the decision, kept apart from the Win32 that gathers inputs.
//!
//! Lumen needs to know whether Group Policy or MDM may refuse it (`knowledge.md` §17.4). The
//! first heuristic counted subkeys under `HKLM\SOFTWARE\Policies\Microsoft\Windows` and
//! `HKLM\SOFTWARE\Microsoft\Enrollments`, and was wrong on every machine: a clean, unjoined
//! Windows 11 24H2 install has 18 default policy subkeys and 32 built-in enrollment entries
//! (31 with `EnrollmentState`).
//!
//! The second attempt, "any enrollment with a `ProviderID`", was also wrong on that same clean
//! install: three built-in enrollments carry one, `Local Authority` (type 28), `Deploy
//! Authority` (type 30) and `Cloud Authority` (type 31). A real MDM enrollment has some other
//! provider (Intune's is `MS DM Server`), so those three are excluded by name.

/// Provider IDs that Windows creates on every install, managed or not.
pub const BUILTIN_ENROLLMENT_PROVIDERS: [&str; 3] =
    ["Local Authority", "Deploy Authority", "Cloud Authority"];

/// What `lumen-winapi` observed about the machine.
#[derive(Debug, Default, Clone)]
pub struct ManagementSignals {
    /// Joined to an Active Directory domain (`NetGetJoinInformation` == NetSetupDomainName).
    pub domain_joined: bool,
    /// Joined to Entra ID / Azure AD (`CloudDomainJoin\JoinInfo` has an entry).
    pub azure_ad_joined: bool,
    /// `ProviderID` values of every entry under `HKLM\SOFTWARE\Microsoft\Enrollments`,
    /// including empty ones.
    pub enrollment_provider_ids: Vec<String>,
}

impl ManagementSignals {
    pub fn is_managed(&self) -> bool {
        self.domain_joined || self.azure_ad_joined || self.has_mdm_enrollment()
    }

    /// An enrollment with a provider that is not one of Windows' built-in authorities.
    fn has_mdm_enrollment(&self) -> bool {
        self.enrollment_provider_ids
            .iter()
            .map(|id| id.trim())
            .any(|id| {
                !id.is_empty()
                    && !BUILTIN_ENROLLMENT_PROVIDERS
                        .iter()
                        .any(|builtin| builtin.eq_ignore_ascii_case(id))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Exactly what a clean, unjoined Windows 11 24H2 VM reported: 29 enrollments with no
    /// provider and the three built-in authorities.
    fn clean_install_providers() -> Vec<String> {
        let mut ids = vec![String::new(); 29];
        ids.extend(["Deploy Authority", "Cloud Authority", "Local Authority"].map(String::from));
        ids
    }

    #[test]
    fn a_clean_unjoined_install_is_not_managed() {
        let signals = ManagementSignals {
            enrollment_provider_ids: clean_install_providers(),
            ..Default::default()
        };
        assert!(!signals.is_managed());
    }

    #[test]
    fn builtin_authorities_match_regardless_of_case() {
        let signals = ManagementSignals {
            enrollment_provider_ids: vec!["local authority".into()],
            ..Default::default()
        };
        assert!(!signals.is_managed());
    }

    #[test]
    fn an_azure_ad_join_is_managed() {
        let signals = ManagementSignals {
            azure_ad_joined: true,
            ..Default::default()
        };
        assert!(signals.is_managed());
    }

    #[test]
    fn an_mdm_enrollment_with_a_provider_is_managed() {
        let mut ids = clean_install_providers();
        ids.push("MS DM Server".into());
        let signals = ManagementSignals {
            enrollment_provider_ids: ids,
            ..Default::default()
        };
        assert!(signals.is_managed());
    }

    #[test]
    fn a_domain_join_is_managed() {
        let signals = ManagementSignals {
            domain_joined: true,
            ..Default::default()
        };
        assert!(signals.is_managed());
    }

    #[test]
    fn whitespace_is_not_a_provider() {
        let signals = ManagementSignals {
            enrollment_provider_ids: vec!["  ".into()],
            ..Default::default()
        };
        assert!(!signals.is_managed());
    }
}
