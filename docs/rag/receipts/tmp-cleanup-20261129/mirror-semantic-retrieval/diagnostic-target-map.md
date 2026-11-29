# Diagnostic target map

Diagnostic-only mapping for the nine frozen positive public tasks. No source excerpts are included. This does not alter questions, query strategies, or rankings.

Ranges are 1-based and inclusive. Byte ranges are 1-based and inclusive over the exact frozen file bytes. Each listed span has a SHA-256 for its source file. Alternate spans are separate accepted evidence paths where noted.

## C-DAP-01

- Span 1 — dapper: `dapper/Readme.md`; lines 263–274; bytes 18194–18653; file SHA-256 `39ae4c8dd31e397e6578ed01affcae7c5c7e1425cf31880f2de3a862d28aebbb`.
  - Behavior check: A useful answer describes automatic expansion of the enumerable into multiple named SQL parameters and demonstrates their value bindings.

## C-DAP-02

- Span 1 — dapper: `dapper/Readme.md`; lines 288–292; bytes 19519–19931; file SHA-256 `39ae4c8dd31e397e6578ed01affcae7c5c7e1425cf31880f2de3a862d28aebbb`.
  - Behavior check: A useful answer contrasts default buffering of the full reader with non-buffered on-demand loading to reduce memory use for huge queries.

## C-DAP-03

- Span 1 — dapper: `dapper/Readme.md`; lines 127–148; bytes 6858–7566; file SHA-256 `39ae4c8dd31e397e6578ed01affcae7c5c7e1425cf31880f2de3a862d28aebbb`.
  - Behavior check: A useful answer states the command is executed repeatedly for each input record and the returned count reflects affected rows (shown equal to record count in the example).

## C-DAP-04

- Span 1 — dapper: `dapper/Dapper.SqlBuilder/Readme.md`; lines 39–55; bytes 2188–3008; file SHA-256 `dadc257f9cc7b3ba6051a5ceffb972e295aaf12794901629da0e24fdf834bf54`.
  - Behavior check: A useful answer explains repeated Where clauses compose into a joined WHERE clause, parameters are merged, and separately templated count and row queries reuse those filters while the row query includes ordering.

## C-NEW-01

- Span 1 — newtonsoft: `newtonsoft/Doc/CustomCreationConverter.aml`; lines 10–22; bytes 343–1121; file SHA-256 `3e1a167d1a75068e745fc6e69c447b5205e601ae18c30ed6ca2302e825dd2fce`.
  - Behavior check: A useful answer says a custom JsonConverter strategy creates the object during deserialization, after which the serializer populates its values; runtime factories are a documented use case.

## C-NEW-02

- Span 1 — newtonsoft: `newtonsoft/Doc/PreserveObjectReferences.aml`; lines 31–40; bytes 1675–2440; file SHA-256 `f4547f708d02cebc38aa3c17bb7910f1b228a83a196e1ee1ff2c1c3997d37dae`.
  - Behavior check: A useful answer identifies reference tracking during serialization/deserialization, an object ID plus a later reference, and reconstruction as two references to one object.

## C-NEW-03

- Span 1 — newtonsoft: `newtonsoft/Doc/SerializationCallbacks.aml`; lines 15–29; bytes 674–1751; file SHA-256 `098a7262f2b919a442548faf6f27f67f163b0d8a89ebb830e567967c5c589310`.
  - Behavior check: A useful answer identifies the four lifecycle callbacks and their attributes; the companion example confirms serialization-before/after and deserialization-before/after roles.
- Span 2 — newtonsoft: `newtonsoft/Src/Newtonsoft.Json.Tests/Documentation/SerializationTests.cs`; lines 161–182; bytes 5540–6343; file SHA-256 `d13041d330e3dd187d00b2a00b377b133a795bdd03107c23d7c17d30af2b4194`.
  - Behavior check: Companion example shows the four attributed methods in lifecycle order and their before/after work.

## C-NEW-04

- Span 1 — newtonsoft: `newtonsoft/Doc/SerializationErrorHandling.aml`; lines 40–57; bytes 2462–3688; file SHA-256 `5345372cc0840e4d026732f199de82e786b1a0986718a2f6a29f4f2c2c73d09f`.
  - Behavior check: A useful answer says handled collection-value errors are logged and deserialization continues; an unhandled error can bubble and be raised again on each parent.

## C-DAP-CTRL-01

- Span 1 — dapper: `dapper/Dapper/SqlMapper.Async.cs`; lines 1298–1348; bytes 90353–92890; file SHA-256 `db398197bcf0ab46a130924adda9d23eb95004867e1a01a0869eaf405db5c647`.
  - Behavior check: A useful answer ties cleanup to the connection state on entry: a connection Dapper opened is closed in finally after enumeration/cancellation cleanup, while one already open is left open; cancellation is passed through the reader operations.

## Scope note

This map covers positive public tasks only. Negative and ambiguous controls remain in the separate score report. It is for diagnosing the source-to-index-to-acquisition-to-selection-to-delivery chain, not for task retuning or revalidation.
