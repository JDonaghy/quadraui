-- comment
/* block
   comment */
CREATE TABLE users (
    id BIGINT PRIMARY KEY,
    name VARCHAR(255) NOT NULL,
    active BOOLEAN DEFAULT TRUE,
    created_at TIMESTAMP
);

SELECT u.id, u.name AS display_name, count(*) AS n
FROM users u
LEFT JOIN orders o ON o.user_id = u.id
WHERE u.active = TRUE AND u.name LIKE 'A%' AND o.total >= 10.5
GROUP BY u.id, u.name
HAVING count(*) > 1
ORDER BY n DESC
LIMIT 10;

INSERT INTO users (id, name) VALUES (1, 'Ann'), (2, NULL);
UPDATE users SET active = FALSE WHERE id IN (1, 2);
SELECT CASE WHEN id > 1 THEN 'big' ELSE 'small' END FROM users;
