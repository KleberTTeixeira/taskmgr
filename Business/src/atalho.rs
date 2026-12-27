//! Leitura e alteração do formato .desktop (freedesktop.org).

/// Valor de uma chave na seção [Desktop Entry].
pub fn valor<'a>(texto: &'a str, chave: &str) -> Option<&'a str> {
    let mut dentro = false;
    for l in texto.lines() {
        let l = l.trim();
        if l.starts_with('[') {
            dentro = l == "[Desktop Entry]";
        } else if dentro {
            if let Some((k, v)) = l.split_once('=') {
                if k.trim() == chave {
                    return Some(v.trim());
                }
            }
        }
    }
    None
}

pub fn nome(texto: &str) -> Option<&str> {
    ["Name[pt_BR]", "Name[pt]", "Name"].iter().find_map(|c| valor(texto, c)).filter(|n| !n.is_empty())
}

pub fn verdadeiro(texto: &str, chave: &str) -> Option<bool> {
    valor(texto, chave).map(|v| v.eq_ignore_ascii_case("true"))
}

/// Troca o valor da chave, ou a inclui no início da seção, preservando o restante do arquivo.
pub fn definir(texto: &str, chave: &str, novo: &str) -> String {
    let mut saida = Vec::new();
    let (mut dentro, mut feito, mut posicao) = (false, false, None);
    for l in texto.lines() {
        let t = l.trim();
        if t.starts_with('[') {
            dentro = t == "[Desktop Entry]";
            saida.push(l.to_string());
            if dentro && posicao.is_none() {
                posicao = Some(saida.len());
            }
            continue;
        }
        if dentro && t.split_once('=').is_some_and(|(k, _)| k.trim() == chave) {
            if !feito {
                saida.push(format!("{chave}={novo}"));
                feito = true;
            }
            continue;
        }
        saida.push(l.to_string());
    }
    if !feito {
        saida.insert(posicao.unwrap_or(saida.len()), format!("{chave}={novo}"));
    }
    saida.join("\n") + "\n"
}

/// Separa um comando em argumentos, com aspas simples, duplas e barra invertida. Não usa shell.
pub fn argumentos(comando: &str) -> Option<Vec<String>> {
    let (mut lista, mut atual, mut ha) = (Vec::new(), String::new(), false);
    let mut aspas: Option<char> = None;
    let mut i = comando.chars();
    while let Some(c) = i.next() {
        match (aspas, c) {
            (Some('\''), '\'') | (Some('"'), '"') => aspas = None,
            (Some('\''), c) => atual.push(c),
            (_, '\\') => {
                atual.push(i.next()?);
                ha = true;
            }
            (Some(_), c) => atual.push(c),
            (None, '\'' | '"') => {
                aspas = Some(c);
                ha = true;
            }
            (None, c) if c.is_whitespace() => {
                if ha {
                    lista.push(std::mem::take(&mut atual));
                    ha = false;
                }
            }
            (None, c) => {
                atual.push(c);
                ha = true;
            }
        }
    }
    if aspas.is_some() {
        return None;
    }
    if ha {
        lista.push(atual);
    }
    (!lista.is_empty()).then_some(lista)
}

#[cfg(test)]
mod testes {
    use super::*;

    const T: &str = "# nota\n[Desktop Entry]\nName=App\nName[pt_BR]=Aplicativo\nHidden=false\n[Desktop Action x]\nName=Outra\n";

    #[test]
    fn le_nome_traduzido() {
        assert_eq!(nome(T), Some("Aplicativo"));
        assert_eq!(valor(T, "Exec"), None);
    }

    #[test]
    fn altera_preservando_o_resto() {
        assert_eq!(definir(T, "Hidden", "true"), T.replace("Hidden=false", "Hidden=true"));
        let n = definir("[Desktop Entry]\nName=A\n[Outra]\nHidden=x\n", "Hidden", "true");
        assert_eq!(n, "[Desktop Entry]\nHidden=true\nName=A\n[Outra]\nHidden=x\n");
    }

    #[test]
    fn separa_argumentos() {
        assert_eq!(argumentos(r#"kate "meu arquivo.txt" 'a "b"' c\ d"#).unwrap(), ["kate", "meu arquivo.txt", "a \"b\"", "c d"]);
        assert_eq!(argumentos("a \"b"), None);
        assert_eq!(argumentos("   "), None);
    }
}
