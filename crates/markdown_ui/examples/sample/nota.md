---
title: Caderno de viagem
tags: [viagem, notas]
---
# Caderno de viagem

Um texto comum com **negrito**, *itálico*, _itálico com sublinhado_, ***os dois juntos***, ~~riscado~~, ==destacado== e `código`. Asteriscos com escape, \*assim\*, continuam visíveis.

Links: [um site](https://example.com "título"), [[Roteiro]], [[Roteiro#Dia 2|segundo dia]], <https://example.com> e @[[Ana]]. Uma etiqueta #viagem/litoral, uma nota de rodapé[^1] e a fórmula $e^{i\pi} + 1 = 0$. ^introducao

## Listas

- Um item com texto longo o bastante para ocupar mais de uma linha, para conferir que a segunda linha começa onde o texto começa
- Outro item com **negrito**
  - Um item dentro do outro
    - E mais um nível
- [ ] Reservar a pousada
- [x] Comprar as passagens com [[Ana]] e `código`
  - [ ] Uma tarefa dentro da outra

1. Primeiro passo
2. Segundo passo, também com texto longo o bastante para continuar na linha de baixo sem perder o alinhamento
   1. Um passo dentro do passo
10. Décimo passo

### Citações e avisos

> Uma citação em duas linhas
> com *ênfase* no meio.
>
> > E outra dentro dela.

> [!tip] Leve água
> A trilha tem **seis quilômetros** e pouca sombra.
>
> - Boné
> - Protetor solar

> [!warning]- Recolhido por padrão
> Este texto aparece ao abrir o aviso.

> [!info]

---

#### Código e tabelas

```rust
fn main() {
    println!("Olá, mundo");
}
```

| Cidade | Dias | Custo |
| :--- | :---: | ---: |
| Paraty | 3 | R$ 900 |
| **Ubatuba** | 2 | R$ 650 |
| [[Ilhabela]] | 4 | R$ 1.200 |

$$
\int_0^1 x^2 \, dx = \frac{1}{3}
$$

##### Imagens e notas incorporadas

![[paisagem.svg|320]]

![Uma imagem que não existe](sumiu.png)

![[Roteiro#Dia 2]]

###### Outros

Um título também pode ser sublinhado
------------------------------------

Texto com %%um comentário%%, <kbd>HTML</kbd> e uma linha\
quebrada.

[^1]: A nota de rodapé, com *ênfase*.

[referência]: https://example.com
