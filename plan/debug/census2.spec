<<<OLD
    use svm::avic::IpiFailure;
    use vlapic::Wakes;

    use super::Census;
===
    use svm::{ExitCode, avic::IpiFailure};
    use vlapic::Wakes;

    use super::{Census, Codes, SPARSE};

    #[test]
    fn a_code_is_counted_in_its_own_slot_or_beside_its_code() {
        let mut codes = Codes::new();
        codes.count(ExitCode::CPUID);
        codes.count(ExitCode::CPUID);
        codes.count(ExitCode::NPF);
        assert_eq!(codes.dense()[0x72], 2, "CPUID");
        assert_eq!(codes.sparse(), [(ExitCode::NPF, 1)]);
        assert_eq!(codes.hottest(), Some((ExitCode::CPUID, 2)));
    }

    #[test]
    fn a_code_past_the_sparse_slots_is_undercounted_rather_than_misplaced() {
        let mut codes = Codes::new();
        for code in 0..=SPARSE as u64 {
            codes.count(ExitCode::from_bits(0x1000 + code));
        }
        assert_eq!(codes.sparse().len(), SPARSE);
        assert!(
            codes
                .sparse()
                .iter()
                .all(|&(code, count)| count == 1 && code.bits() < 0x1000 + SPARSE as u64)
        );
    }
>>>
