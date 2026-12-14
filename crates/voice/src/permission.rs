//! Permisiunea de microfon.
//!
//! Pe Windows, un microfon blocat din setări dă o eroare clară la deschidere.
//! Pe macOS nu: fluxul pornește normal, dar aduce doar liniște. De aceea
//! întrebăm sistemul înainte.

/// Ce îi spunem utilizatorului (și cum recunoaștem cazul în stare).
pub const DENIED: &str = "Natrix nu are voie la microfon. Permite accesul din setările sistemului, apoi repornește aplicația.";

/// Utilizatorul (sau o politică a calculatorului) a refuzat accesul. Dacă încă
/// n-a fost întrebat, răspunsul e `false`: sistemul întreabă la deschidere.
#[cfg(target_os = "macos")]
pub fn denied() -> bool {
    use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};
    // SAFETY: doar citim o constantă a sistemului și starea permisiunii.
    let status = unsafe {
        let Some(audio) = AVMediaTypeAudio else {
            return false;
        };
        AVCaptureDevice::authorizationStatusForMediaType(audio)
    };
    status == AVAuthorizationStatus::Denied || status == AVAuthorizationStatus::Restricted
}

#[cfg(not(target_os = "macos"))]
pub fn denied() -> bool {
    false
}
