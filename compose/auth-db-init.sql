-- The Auth database of the development stack: the role and schema that
-- Supabase Auth (GoTrue) needs before its first start. GoTrue creates its
-- tables in `auth` with its own migrations, and grants the `postgres`
-- superuser select on them, so the database keeps the image's default user.
-- Source: hack/init_postgres.sql in github.com/supabase/auth.
CREATE USER supabase_auth_admin NOINHERIT CREATEROLE LOGIN NOREPLICATION PASSWORD 'auth';
CREATE SCHEMA IF NOT EXISTS auth AUTHORIZATION supabase_auth_admin;
GRANT CREATE ON DATABASE postgres TO supabase_auth_admin;
ALTER USER supabase_auth_admin SET search_path = 'auth';
