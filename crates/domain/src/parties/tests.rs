use super::*;

#[test]
fn official_alphanumeric_cnpj_and_numeric_cnpjs_are_valid() {
    // Exemplo publicado pela Receita Federal para o formato alfanumérico.
    let official = Cnpj::parse("12ABC34501DE35").unwrap();
    assert!(official.is_alphanumeric());
    assert_eq!(official.formatted(), "12.ABC.345/01DE-35");
    for (input, normalized) in [
        ("12.abc.345/01de-35", "12ABC34501DE35"),
        (" 12.ABC.345/01DE-35 ", "12ABC34501DE35"),
        ("11.222.333/0001-81", "11222333000181"),
        ("01234567000195", "01234567000195"),
        ("00ABCDEF000157", "00ABCDEF000157"),
        ("A1B2C3D4000193", "A1B2C3D4000193"),
        ("ZZZZZZZZ000191", "ZZZZZZZZ000191"),
        ("AAAAAAAAAAAA45", "AAAAAAAAAAAA45"),
    ] {
        let parsed = Cnpj::parse(input).unwrap_or_else(|e| panic!("{input}: {e}"));
        assert_eq!(parsed.as_str(), normalized);
        // Ida e volta pela forma pontuada preserva letras e zeros à esquerda.
        assert_eq!(Cnpj::parse(&parsed.formatted()).unwrap(), parsed);
    }
    assert!(!Cnpj::parse("01234567000195").unwrap().is_alphanumeric());
}

#[test]
fn invalid_cnpjs_are_refused_with_reason_and_without_echo() {
    for (input, error) in [
        ("12ABC34501DE36", IdentityError::CnpjCheckDigits),
        ("12ABC34501DE53", IdentityError::CnpjCheckDigits),
        ("11222333000182", IdentityError::CnpjCheckDigits),
        ("12ABC34501DEA5", IdentityError::CnpjFormat),
        ("12ABC34501DE3", IdentityError::CnpjFormat),
        ("12ABC34501DE355", IdentityError::CnpjFormat),
        ("12ÁBC34501DE35", IdentityError::CnpjFormat),
        ("12ABC345*1DE35", IdentityError::CnpjFormat),
        ("", IdentityError::CnpjFormat),
        ("00000000000000", IdentityError::Trivial),
    ] {
        let refused = Cnpj::parse(input).unwrap_err();
        assert_eq!(refused, error, "{input}");
        if !input.is_empty() {
            assert!(!refused.to_string().contains(input));
        }
    }
}

#[test]
fn single_substitutions_are_detected_except_differences_multiple_of_eleven() {
    // O dígito verificador é módulo 11 com pesos de 2 a 9. Com letras (valores de 17 a
    // 42), uma troca cuja diferença de valor é múltipla de 11 (por exemplo B e 7) não
    // altera o resto e passa na conferência. É propriedade do algoritmo oficial; a
    // conferência humana do documento continua necessária.
    let base = "12ABC34501DE35";
    let mut undetected = 0;
    for position in 0..12 {
        for replacement in ('0'..='9').chain('A'..='Z') {
            let mut chars: Vec<char> = base.chars().collect();
            if chars[position] == replacement {
                continue;
            }
            let difference = (replacement as i32 - chars[position] as i32).rem_euclid(11);
            chars[position] = replacement;
            let changed: String = chars.into_iter().collect();
            let accepted = Cnpj::parse(&changed).is_ok();
            assert_eq!(accepted, difference == 0, "{changed}");
            undetected += usize::from(accepted);
        }
    }
    assert!(undetected > 0);
    for position in 12..14 {
        for replacement in '0'..='9' {
            let mut chars: Vec<char> = base.chars().collect();
            if chars[position] == replacement {
                continue;
            }
            chars[position] = replacement;
            let changed: String = chars.into_iter().collect();
            assert!(Cnpj::parse(&changed).is_err(), "{changed}");
        }
    }
}

#[test]
fn cpf_keeps_leading_zeros_checks_digits_and_masks() {
    for (input, normalized) in [
        ("529.982.247-25", "52998224725"),
        ("01234567890", "01234567890"),
        ("00000001910", "00000001910"),
    ] {
        assert_eq!(Cpf::parse(input).unwrap().as_str(), normalized);
    }
    let cpf = Cpf::parse("01234567890").unwrap();
    assert_eq!(cpf.formatted(), "012.345.678-90");
    assert_eq!(cpf.masked(), "***.345.678-**");
    for (input, error) in [
        ("52998224724", IdentityError::CpfCheckDigits),
        ("5299822472", IdentityError::CpfFormat),
        ("5299822472A", IdentityError::CpfFormat),
        ("11111111111", IdentityError::Trivial),
        ("00000000000", IdentityError::Trivial),
    ] {
        assert_eq!(Cpf::parse(input).unwrap_err(), error, "{input}");
    }
}

#[test]
fn tax_id_follows_the_party_kind_and_masks_only_cpf() {
    assert!(TaxId::parse_for(PartyKind::Person, "12ABC34501DE35").is_err());
    assert!(TaxId::parse_for(PartyKind::Company, "52998224725").is_err());
    let cnpj = TaxId::parse_for(PartyKind::Company, "12abc34501de35").unwrap();
    assert_eq!(cnpj.display(false), "12.ABC.345/01DE-35");
    assert_eq!(cnpj.export(false), "12ABC34501DE35");
    let cpf = TaxId::parse_for(PartyKind::Person, "529.982.247-25").unwrap();
    assert_eq!(cpf.display(false), "***.982.247-**");
    assert_eq!(cpf.display(true), "529.982.247-25");
    assert_eq!(cpf.export(false), "***.982.247-**");
    assert_eq!(cpf.export(true), "52998224725");
}

#[test]
fn address_registration_and_bank_fields_are_normalized() {
    assert_eq!(uf("sc").unwrap(), "SC");
    assert!(uf("XX").is_err());
    assert_eq!(cep("").unwrap(), None);
    assert_eq!(cep("88015-200").unwrap().as_deref(), Some("88015200"));
    assert!(cep("8801520").is_err());
    assert_eq!(registration(" sc-123456/d ").unwrap(), "SC-123456/D");
    assert!(registration("---").is_err());
    assert!(registration("A B").is_err());
    assert_eq!(bank_code("001").unwrap(), "001");
    assert!(bank_code("1").is_err());
    assert_eq!(branch("1234-x").unwrap(), "1234-X");
    assert!(branch("123456").is_err());
    assert_eq!(account_number("12345-6").unwrap(), "12345-6");
    assert_eq!(account_number("000123456X").unwrap(), "000123456-X");
    assert!(account_number("12A45-6").is_err());
    assert_eq!(account_mask("000123456-X"), "****456X");
}

#[test]
fn capabilities_never_grant_bank_or_personal_data_implicitly() {
    let admin = Capabilities::resolve(&[], true, true);
    assert!(admin.view && admin.manage);
    assert!(!admin.personal_data && !admin.bank_view && !admin.bank_manage);
    let admin_without_mfa = Capabilities::resolve(&[], true, false);
    assert!(admin_without_mfa.view && !admin_without_mfa.manage);
    let member = Capabilities::resolve(&[], false, true);
    assert_eq!(member, Capabilities::default());
    let bank = Capabilities::resolve(&[Capability::BankManage], false, false);
    assert!(bank.bank_view && bank.bank_manage && !bank.view);
}

#[test]
fn search_key_ignores_accents_case_and_spacing() {
    assert_eq!(
        search_key("  Construtora   AÇÃO Fictícia "),
        "construtora acao ficticia"
    );
    assert_eq!(document_prefix("12.ABC"), Some("12ABC".into()));
    assert_eq!(document_prefix("Aurora"), None);
    assert_eq!(document_prefix("12"), None);
    assert_eq!(document_prefix("A1B"), None);
}

#[test]
fn import_reads_rows_reports_problems_and_duplicates_in_the_text() {
    let text = "tipo;documento;nome;nome_fantasia;papel;email;telefone;municipio;uf;cep\n\
        PJ;12.abc.345/01de-35;Fornecedora Fictícia Ltda;Fictícia;fornecedor;compras@example.invalid;(48) 3333-0000;Florianópolis;sc;\n\
        PF;012.345.678-90;Maria Fictícia;;cliente;;;;;\n\
        PJ;12ABC34501DE36;Errada;;fornecedor;;;;;\n\
        PJ;12ABC34501DE35;Repetida;;ambos;;;;;\n\
        XX;1;Sem tipo;;cliente;;;;;";
    let (rows, problems) = parse_import(text).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].tax_id.as_str(), "12ABC34501DE35");
    assert_eq!(rows[0].uf, Some("SC"));
    assert_eq!(rows[0].phone.as_deref(), Some("4833330000"));
    assert!(rows[0].supplier && !rows[0].client);
    assert_eq!(rows[1].tax_id.as_str(), "01234567890");
    assert_eq!(rows[1].cep, None);
    assert_eq!(
        problems.iter().map(|p| p.line).collect::<Vec<_>>(),
        vec![4, 5, 6]
    );
    assert!(problems[1].reason.contains("linha 2"));
    assert!(problems.iter().all(|p| !p.reason.contains("12ABC")));
    let too_many = "PF;01234567890;Nome Fictício;;cliente\n".repeat(IMPORT_MAX_LINES + 1);
    assert!(parse_import(&too_many).is_err());
    assert!(parse_import("tipo;documento\n").is_err());
}
