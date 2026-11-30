DO $$
BEGIN
    IF EXISTS (
        SELECT 1
        FROM site
        WHERE NOT EXISTS (
            SELECT 1
            FROM role
            WHERE role.site_id = site.site_id
                AND role.name = 'member'
                AND role.deleted_at IS NULL
        )
    ) THEN
        RAISE EXCEPTION 'staff role migration requires an active member role in every site';
    END IF;

    IF EXISTS (
        SELECT 1
        FROM role
        WHERE lower(name) = 'staff'
    ) THEN
        RAISE EXCEPTION 'staff role migration cannot adopt an existing role named staff';
    END IF;
END $$;

INSERT INTO role (
    site_id,
    name,
    description,
    is_virtual,
    parent_role_id,
    revision,
    created_at
)
SELECT
    site.site_id,
    'staff',
    'Staff designation marker without inherent permissions',
    false,
    member.role_id,
    1,
    now()
FROM site
JOIN role member
    ON member.site_id = site.site_id
    AND member.name = 'member'
    AND member.deleted_at IS NULL;
