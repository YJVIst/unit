CREATE TABLE site_domains (
 id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
 origin text NOT NULL UNIQUE,
 enabled boolean NOT NULL DEFAULT false,
 checked_at timestamptz,
 dns_ok boolean NOT NULL DEFAULT false,
 https_ok boolean NOT NULL DEFAULT false,
 detail text NOT NULL DEFAULT '等待检查',
 created_at timestamptz NOT NULL DEFAULT now()
);
