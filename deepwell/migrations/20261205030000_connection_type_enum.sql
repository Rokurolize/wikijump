CREATE TYPE connection_type AS ENUM (
    'include-messy',
    'include-elements',
    'component',
    'link',
    'redirect'
);

ALTER TABLE page_connection
    DROP CONSTRAINT page_connection_connection_type_check;
ALTER TABLE page_connection_missing
    DROP CONSTRAINT page_connection_missing_connection_type_check;

ALTER TABLE page_connection
    ALTER COLUMN connection_type TYPE connection_type
    USING connection_type::text::connection_type;
ALTER TABLE page_connection_missing
    ALTER COLUMN connection_type TYPE connection_type
    USING connection_type::text::connection_type;

ALTER TABLE page_connection
    ADD CONSTRAINT page_connection_connection_type_check
    CHECK (length(connection_type::text) > 0);
ALTER TABLE page_connection_missing
    ADD CONSTRAINT page_connection_missing_connection_type_check
    CHECK (length(connection_type::text) > 0);
