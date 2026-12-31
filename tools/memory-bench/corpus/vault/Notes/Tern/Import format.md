# Import format of Tern

## Columns

`date`, `amount`, `payee` and `memo`, in any order. Extra columns are kept in the memo.

## Dates

Tern reads `2026-03-31` and `31/03/2026`. It refuses `03/31/26`, because it cannot tell the month from
the day.

## Size

Files up to 20 MB. Larger ones must be split by year.

## Duplicates

Two rows with the same date, amount and payee count as one, unless the memo differs.
