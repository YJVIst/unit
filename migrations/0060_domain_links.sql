ALTER TABLE site_domains ADD COLUMN for_links boolean NOT NULL DEFAULT false,
    ADD CONSTRAINT link_domain_enabled CHECK (NOT for_links OR (enabled AND dns_ok AND https_ok));
CREATE UNIQUE INDEX site_domains_single_link_site ON site_domains (for_links) WHERE for_links;

-- Restore tools also disable aliases directly before asking for a fresh site check.
CREATE FUNCTION clear_unavailable_link_site() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    NEW.for_links := false;
    RETURN NEW;
END
$$;
CREATE TRIGGER clear_unavailable_link_site BEFORE UPDATE OF enabled, dns_ok, https_ok ON site_domains
    FOR EACH ROW WHEN (NEW.for_links AND NOT (NEW.enabled AND NEW.dns_ok AND NEW.https_ok))
    EXECUTE FUNCTION clear_unavailable_link_site();
