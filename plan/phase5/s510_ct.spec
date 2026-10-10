<<<OLD
        assert!(census.unarmed(), "the first is reported");
        assert!(!census.unarmed());
===
        assert!(census.unarmed(), "the first is reported");
        assert!(!census.unarmed());
        assert!(census.beyond_reach(), "the first is reported");
        assert!(!census.beyond_reach());
>>>
<<<OLD
        assert_eq!((lifetime.unarmed, census.window.unarmed), (2, 0));
===
        assert_eq!((lifetime.unarmed, census.window.unarmed), (2, 0));
        assert_eq!((lifetime.beyond_reach, census.window.beyond_reach), (2, 0));
>>>
